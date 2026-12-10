"""Tier 4: Full-scenario user journeys and design-rules §5.1 screenshot verification."""

from __future__ import annotations

from contextlib import ExitStack
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image

if __package__:
    from . import harness
else:
    import harness

_STACK: ExitStack | None = None
_BASE_URL: str = ""
_CONFIG: harness.E2EConfig | None = None
_BROWSER: harness.BrowserSession | None = None

BASELINE_SCREENSHOTS: tuple[str, ...] = (
    "01_desktop_1280x720_rest.png",
    "02_tablet_768x1024_rest.png",
    "03_mobile_390x844_rest.png",
    "04_desktop_reduced_motion.png",
    "08_hub_desktop_1280x720.png",
)

M5_MODAL_SCREENSHOTS: tuple[str, ...] = (
    "05_desktop_craft_drawer.png",
    "06_desktop_minimap_modal.png",
    "07_desktop_custom_rules_modal.png",
)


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


def _screenshots_dir() -> Path | None:
    assert _CONFIG is not None
    return _CONFIG.screenshots_dir


def _blockheads_summary() -> dict[str, object]:
    summary = harness.http_get(_BASE_URL, "/api/hub/summary").json()
    for game in summary.get("games", []):
        if game.get("gameId") == "blockheads":
            return game
    raise AssertionError(f"blockheads missing from /api/hub/summary: {summary}")


class Tier4ScenarioTests(unittest.TestCase):
    """5 end-to-end journey tests including live ranking flow and visual artifact manifest."""

    # ------------------------------------------------------------------
    # EXPECTED_PASS_NOW (2 baseline tests)
    # ------------------------------------------------------------------

    def test_t4_b1_ranked_run_leaderboard_and_hub_baseline(self) -> None:
        before_entries = int(_blockheads_summary()["totalEntries"])

        nick = "T4BaseHero"
        payload = harness.make_score_payload(
            nickname=nick,
            days_survived=25,
            deepest_depth=60,
            bench_tier=4,
            blocks_mined=400,
            ores_smelted=30,
            items_crafted=40,
            mobs_defeated=8,
        )
        post_resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t4_b1"),
        )
        self.assertEqual(
            post_resp.status,
            201,
            f"baseline ranked score POST failed: status={post_resp.status}, body={post_resp.text()}",
        )
        posted = post_resp.json()
        entry = posted["entry"]
        self.assertEqual(entry["nickname"], nick)
        self.assertGreater(entry["score"], 0)
        rank = int(entry["rank"])
        self.assertGreaterEqual(rank, 1)

        after_entries = int(_blockheads_summary()["totalEntries"])
        self.assertEqual(
            after_entries,
            before_entries + 1,
            f"expected /api/hub/summary totalEntries to increment by 1 ({before_entries} -> {after_entries})",
        )

        lb = harness.http_get(_BASE_URL, "/api/arcade/blockheads/leaderboard?limit=50").json()
        if rank <= 50:
            self.assertTrue(
                any(
                    row["id"] == entry["id"]
                    and row["nickname"] == nick
                    and row["score"] == entry["score"]
                    for row in lb["leaderboard"]
                ),
                f"submitted run ({nick!r}, score={entry['score']}, rank={rank}) missing from top-50 leaderboard",
            )

        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            board_body = page.locator("#bhBoardBody").first
            page.wait_for_function(
                """() => {
                    const el = document.getElementById('bhBoardBody');
                    return el && el.querySelectorAll('tr').length > 0 && !el.textContent.includes('불러오는 중');
                }""",
                timeout=5000,
            )
            self.assertGreaterEqual(board_body.locator("tr").count(), 1)
            self.assertEqual(board_body.locator(".empty-note").count(), 0)
            if rank <= 10:
                self.assertIn(nick, (board_body.text_content() or ""))

            # Also verify live browser UI submission form increments totalEntries cleanly.
            nick_input = page.locator("#bhNickInput").first
            submit_btn = harness.seam(page, "bh-score-submit", "#bhSubmitBtn")
            status_el = page.locator("#bhSubmitStatus").first
            self.assertTrue(harness.is_visible_within(nick_input, timeout_ms=2000))
            nick_input.fill("T4UiBase")
            submit_btn.click()

            page.wait_for_function(
                """() => {
                    const el = document.getElementById('bhSubmitStatus');
                    return el && el.textContent.includes('등록 완료');
                }""",
                timeout=5000,
            )
            self.assertIn("등록 완료", (status_el.text_content() or ""))

            final_entries = int(_blockheads_summary()["totalEntries"])
            self.assertEqual(final_entries, after_entries + 1)

            hub_page = harness.goto_page(session, f"{_BASE_URL}/", timeout_ms=_boot_timeout_ms())
            expected_count_token = f"총 {final_entries}기록"
            hub_page.wait_for_function(
                f"() => (document.getElementById('meta-blockheads')?.textContent || '').includes('{expected_count_token}')",
                timeout=5000,
            )
            meta_text = (hub_page.locator("#meta-blockheads").first.text_content() or "").strip()
            self.assertIn(expected_count_token, meta_text)
            if rank == 1:
                self.assertIn(nick, meta_text)
                self.assertIn(f"{entry['score']:,}점", meta_text)
            session.assert_clean_runtime(self)

    def test_t4_c1_baseline_visual_and_accessibility_screenshots(self) -> None:
        configured_dir = _screenshots_dir()
        temp_ctx = tempfile.TemporaryDirectory(prefix="bh_e2e_t4c1_") if configured_dir is None else None
        out_dir = configured_dir if configured_dir is not None else Path(temp_ctx.name)  # type: ignore[union-attr]
        out_dir.mkdir(parents=True, exist_ok=True)

        try:
            capture_specs = (
                ("01_desktop_1280x720_rest.png", "/blockheads", (1280, 720), "no-preference", 100),
                ("02_tablet_768x1024_rest.png", "/blockheads", (768, 1024), "no-preference", 100),
                ("03_mobile_390x844_rest.png", "/blockheads", (390, 844), "no-preference", 64),
                ("04_desktop_reduced_motion.png", "/blockheads", (1280, 720), "reduce", 100),
            )
            captured_meta: dict[str, dict[str, object]] = {}

            for filename, path, viewport, reduced_motion, min_colors in capture_specs:
                with _browser().open_page(viewport=viewport, reduced_motion=reduced_motion) as session:
                    boot = harness.boot_blockheads(
                        session,
                        _BASE_URL,
                        seed=42,
                        path=path,
                        timeout_ms=_boot_timeout_ms(),
                    )
                    target = out_dir / filename
                    session.page.screenshot(path=str(target), full_page=False)
                    self.assertTrue(target.is_file() and target.stat().st_size > 1024)

                    canvas_img = harness.capture_canvas_image(session.page)
                    unique_rgba = harness.count_unique_rgba(canvas_img)
                    self.assertGreaterEqual(unique_rgba, min_colors, f"{filename}: blank canvas")

                    with Image.open(target) as shot:
                        shot_w, shot_h = shot.size
                    self.assertEqual(shot_w, viewport[0], f"{filename}: unexpected screenshot width")

                    contrast = harness.audit_page_contrast(session.page)
                    self.assertGreaterEqual(
                        contrast["checkedCount"],
                        10,
                        f"{filename}: contrast audit evaluated too few elements: {contrast}",
                    )
                    self.assertEqual(
                        contrast["failures"],
                        [],
                        f"{filename}: WCAG 2.1 sRGB contrast failures: {contrast['failures']}",
                    )
                    captured_meta[filename] = {
                        "viewportPx": {"width": shot_w, "height": shot_h},
                        "reducedMotion": reduced_motion,
                        "backend": boot.backend_badge,
                        "bootDurationSec": round(boot.boot_ms / 1000.0, 3),
                        "canvasUniqueRgba": unique_rgba,
                        "wcagMinNormalRatio": contrast["minNormalRatio"],
                        "wcagFailureCount": contrast["failureCount"],
                        "fileBytes": target.stat().st_size,
                    }
                    session.assert_clean_runtime(self)

            with _browser().open_page(viewport=(1280, 720)) as session:
                hub_page = harness.goto_page(session, f"{_BASE_URL}/", timeout_ms=_boot_timeout_ms())
                hub_page.wait_for_function(
                    """() => {
                        const el = document.getElementById('hubOnlineText');
                        return el && !el.textContent.includes('확인 중');
                    }""",
                    timeout=5000,
                )
                harness.wait_frames(session.page, 2)
                hub_target = out_dir / "08_hub_desktop_1280x720.png"
                session.page.screenshot(path=str(hub_target), full_page=False)
                self.assertTrue(hub_target.is_file() and hub_target.stat().st_size > 1024)
                with Image.open(hub_target) as hub_shot:
                    hub_w, hub_h = hub_shot.size
                self.assertEqual(hub_w, 1280)
                hub_contrast = harness.audit_page_contrast(session.page)
                self.assertGreaterEqual(
                    hub_contrast["checkedCount"],
                    5,
                    f"Hub (/): contrast audit evaluated too few elements: {hub_contrast}",
                )
                self.assertEqual(
                    hub_contrast["failures"],
                    [],
                    f"Hub (/): WCAG 2.1 sRGB contrast failures: {hub_contrast['failures']}",
                )
                captured_meta["08_hub_desktop_1280x720.png"] = {
                    "viewportPx": {"width": hub_w, "height": hub_h},
                    "wcagMinNormalRatio": hub_contrast["minNormalRatio"],
                    "wcagFailureCount": hub_contrast["failureCount"],
                    "fileBytes": hub_target.stat().st_size,
                }
                session.assert_clean_runtime(self)

            report_path = harness.record_design_rules_metrics(
                out_dir,
                "baseline_screenshots",
                captured_meta,
            )
            self.assertIsNotNone(report_path)
            assert report_path is not None
            self.assertTrue(report_path.is_file())
            parsed = json.loads(report_path.read_text(encoding="utf-8"))
            self.assertEqual(parsed.get("colourSpace"), "sRGB")
            for name in BASELINE_SCREENSHOTS:
                self.assertIn(name, parsed["baseline_screenshots"])
        finally:
            if temp_ctx is not None:
                temp_ctx.cleanup()

    # ------------------------------------------------------------------
    # EXPECTED_CLEAN_ASSERTION_FAIL_PRE_M5 (3 v1.6.x tests)
    # ------------------------------------------------------------------

    def test_t4_a_deterministic_playthrough_and_reload_persistence(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            for required_tid in (
                "bh-canvas",
                "bh-inventory",
                "bh-bh-switcher",
                "bh-minimap-btn",
                "bh-custom-rules-btn",
                "bh-score-submit",
            ):
                self.assertTrue(
                    harness.is_visible_within(harness.seam(page, required_tid), timeout_ms=1000),
                    f"Scenario A playthrough requires M5 seam [data-testid='{required_tid}']",
                )
            craft_drawer = harness.seam(page, "bh-craft-drawer")
            self.assertTrue(
                harness.is_attached_within(craft_drawer, timeout_ms=1000),
                "Scenario A playthrough requires M5 seam [data-testid='bh-craft-drawer']",
            )

            inv_initial = harness.seam(page, "bh-inventory").inner_text()
            time_initial = (harness.seam(page, "bh-time-meta", "#bhTimeMeta").text_content() or "").strip()

            # 1. Tap canvas and verify visible world pixel delta.
            canvas = harness.seam(page, "bh-canvas")
            box = canvas.bounding_box()
            self.assertIsNotNone(box)
            assert box is not None
            img_before = harness.capture_canvas_image(page)
            page.mouse.click(box["x"] + box["width"] * 0.65, box["y"] + box["height"] * 0.55)
            page.wait_for_timeout(450)
            harness.wait_frames(page, 3)
            img_after = harness.capture_canvas_image(page)
            self.assertGreaterEqual(
                harness.compute_mean_abs_pixel_diff(img_before, img_after),
                0.5,
                "Scenario A canvas tap must produce an observable pixel delta",
            )

            # 2. Open craft drawer and craft a starter recipe so inventory mutates BEFORE reload.
            page.mouse.click(box["x"] + box["width"] * 0.5, box["y"] + box["height"] * 0.5)
            self.assertTrue(
                harness.is_visible_within(craft_drawer, timeout_ms=2000),
                "tapping Spawn Portal must open [data-testid='bh-craft-drawer']",
            )
            craft_btn = craft_drawer.locator("button:not([disabled])").filter(has_text="제작").first
            self.assertTrue(
                harness.is_visible_within(craft_btn, timeout_ms=1500),
                "Scenario A requires an enabled craft button to mutate inventory before reload",
            )
            craft_btn.click()
            page.wait_for_timeout(400)
            harness.wait_frames(page, 3)
            page.keyboard.press("Escape")
            harness.wait_frames(page, 2)

            inv_after_craft = harness.seam(page, "bh-inventory").inner_text()
            self.assertNotEqual(
                inv_after_craft,
                inv_initial,
                "Scenario A persistence check requires inventory mutation before reload",
            )

            # 3. Toggle circular minimap, verify non-blank canvas, and close.
            harness.seam(page, "bh-minimap-btn").click()
            minimap_modal = harness.seam(page, "bh-minimap-modal")
            minimap_canvas = harness.seam(page, "bh-minimap-canvas")
            self.assertTrue(
                harness.is_visible_within(minimap_modal, timeout_ms=1500),
                "clicking bh-minimap-btn must open [data-testid='bh-minimap-modal']",
            )
            self.assertTrue(
                harness.is_visible_within(minimap_canvas, timeout_ms=1500),
                "minimap modal must show [data-testid='bh-minimap-canvas']",
            )
            map_img = harness.capture_canvas_image(page, selector='[data-testid="bh-minimap-canvas"]')
            self.assertGreaterEqual(
                harness.count_unique_rgba(map_img),
                6,
                "minimap canvas must render visible fog-of-war / terrain data",
            )
            page.keyboard.press("Escape")
            harness.wait_frames(page, 2)
            self.assertFalse(minimap_modal.is_visible(), "closing minimap must hide bh-minimap-modal")

            # 4. Inspect Custom Rules modal and cancel without applying; ranked submit must stay enabled.
            harness.seam(page, "bh-custom-rules-btn").click()
            rules_modal = harness.seam(page, "bh-custom-rules-modal")
            self.assertTrue(
                harness.is_visible_within(rules_modal, timeout_ms=1500),
                "clicking bh-custom-rules-btn must open [data-testid='bh-custom-rules-modal']",
            )
            cancel_rules_btn = harness.seam(page, "bh-cancel-rules-btn")
            if harness.is_visible_within(cancel_rules_btn, timeout_ms=300):
                cancel_rules_btn.click()
            else:
                page.keyboard.press("Escape")
            harness.wait_frames(page, 2)
            self.assertFalse(rules_modal.is_visible(), "cancelling Custom Rules must close modal")
            self.assertFalse(
                harness.seam(page, "bh-score-submit").is_disabled(),
                "merely inspecting and cancelling Custom Rules must NOT disable bh-score-submit",
            )

            # 5. Same-context reload and verify mutated inventory persisted.
            harness.reload_blockheads(session, timeout_ms=_boot_timeout_ms())
            inv_reloaded = harness.seam(session.page, "bh-inventory").inner_text()
            self.assertEqual(
                inv_reloaded,
                inv_after_craft,
                "mutated crafted inventory must persist across same-context reload",
            )
            self.assertTrue(
                bool((harness.seam(session.page, "bh-time-meta", "#bhTimeMeta").text_content() or "").strip()),
                f"time meta missing after reload (initial={time_initial!r})",
            )
            session.assert_clean_runtime(self)

    def test_t4_b2_v16_extended_ranked_run_leaderboard_and_hub(self) -> None:
        before_entries = int(_blockheads_summary()["totalEntries"])

        nick = "T4V16Hero"
        payload = harness.make_score_payload(
            nickname=nick,
            days_survived=30,
            blocks_mined=1200,
            ores_smelted=80,
            items_crafted=95,
            deepest_depth=210,
            mobs_defeated=18,
            bench_tier=9,
            custom_rules_enabled=False,
        )
        post_resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t4_b2"),
        )
        self.assertEqual(
            post_resp.status,
            201,
            f"v1.6.x extended ranked run (depth=210, benchTier=9) must be accepted (201), got {post_resp.status}: {post_resp.text()}",
        )
        posted = post_resp.json()
        entry = posted["entry"]
        self.assertEqual(entry["nickname"], nick)
        self.assertGreater(entry["score"], 0)
        rank = int(entry["rank"])
        self.assertGreaterEqual(rank, 1)

        after_entries = int(_blockheads_summary()["totalEntries"])
        self.assertEqual(
            after_entries,
            before_entries + 1,
            f"expected /api/hub/summary totalEntries to increment by 1 ({before_entries} -> {after_entries})",
        )

        lb = harness.http_get(_BASE_URL, "/api/arcade/blockheads/leaderboard?limit=50").json()
        if rank <= 50:
            self.assertTrue(
                any(
                    row["id"] == entry["id"]
                    and row["nickname"] == nick
                    and row["score"] == entry["score"]
                    for row in lb["leaderboard"]
                ),
                f"submitted extended run ({nick!r}, score={entry['score']}, rank={rank}) missing from top-50 leaderboard",
            )

        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            self.assertTrue(
                harness.is_visible_within(harness.seam(session.page, "bh-score-submit"), timeout_ms=1000),
                "M5 score submit seam [data-testid='bh-score-submit'] must be visible",
            )
            board_body = session.page.locator("#bhBoardBody").first
            session.page.wait_for_function(
                """() => {
                    const el = document.getElementById('bhBoardBody');
                    return el && el.querySelectorAll('tr').length > 0 && !el.textContent.includes('불러오는 중');
                }""",
                timeout=5000,
            )
            self.assertGreaterEqual(board_body.locator("tr").count(), 1)
            if rank <= 10:
                self.assertIn(nick, (board_body.text_content() or ""))

            hub_page = harness.goto_page(session, f"{_BASE_URL}/", timeout_ms=_boot_timeout_ms())
            expected_count_token = f"총 {after_entries}기록"
            hub_page.wait_for_function(
                f"() => (document.getElementById('meta-blockheads')?.textContent || '').includes('{expected_count_token}')",
                timeout=5000,
            )
            meta_text = (hub_page.locator("#meta-blockheads").first.text_content() or "").strip()
            self.assertIn(expected_count_token, meta_text)
            if rank == 1:
                self.assertIn(nick, meta_text)
                self.assertIn(f"{entry['score']:,}점", meta_text)
            session.assert_clean_runtime(self)

    def test_t4_c2_v16_modal_screenshots_and_full_manifest(self) -> None:
        configured_dir = _screenshots_dir()
        temp_ctx = tempfile.TemporaryDirectory(prefix="bh_e2e_t4c2_") if configured_dir is None else None
        out_dir = configured_dir if configured_dir is not None else Path(temp_ctx.name)  # type: ignore[union-attr]
        out_dir.mkdir(parents=True, exist_ok=True)

        try:
            with _browser().open_page(viewport=(1280, 720)) as session:
                harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
                page = session.page

                minimap_btn = harness.seam(page, "bh-minimap-btn")
                rules_btn = harness.seam(page, "bh-custom-rules-btn")
                craft_drawer = harness.seam(page, "bh-craft-drawer")

                self.assertTrue(
                    harness.is_visible_within(minimap_btn, timeout_ms=1000),
                    "M5 minimap modal trigger [data-testid='bh-minimap-btn'] required for 06_desktop_minimap_modal.png",
                )
                self.assertTrue(
                    harness.is_visible_within(rules_btn, timeout_ms=1000),
                    "M5 custom rules modal trigger [data-testid='bh-custom-rules-btn'] required for 07_desktop_custom_rules_modal.png",
                )
                self.assertTrue(
                    harness.is_attached_within(craft_drawer, timeout_ms=1000),
                    "M5 craft drawer [data-testid='bh-craft-drawer'] required for 05_desktop_craft_drawer.png",
                )

                # 05: Craft drawer
                canvas = harness.seam(page, "bh-canvas")
                box = canvas.bounding_box()
                assert box is not None
                page.mouse.click(box["x"] + box["width"] * 0.5, box["y"] + box["height"] * 0.5)
                self.assertTrue(
                    harness.is_visible_within(craft_drawer, timeout_ms=2000),
                    "tapping Spawn Portal must open craft drawer for 05_desktop_craft_drawer.png",
                )
                page.screenshot(path=str(out_dir / "05_desktop_craft_drawer.png"), full_page=False)
                page.keyboard.press("Escape")
                harness.wait_frames(page, 2)

                # 06: Circular minimap modal
                minimap_btn.click()
                self.assertTrue(
                    harness.is_visible_within(harness.seam(page, "bh-minimap-modal"), timeout_ms=1500),
                    "minimap modal must open for 06_desktop_minimap_modal.png",
                )
                page.screenshot(path=str(out_dir / "06_desktop_minimap_modal.png"), full_page=False)
                page.keyboard.press("Escape")
                harness.wait_frames(page, 2)

                # 07: Custom rules modal
                rules_btn.click()
                self.assertTrue(
                    harness.is_visible_within(harness.seam(page, "bh-custom-rules-modal"), timeout_ms=1500),
                    "custom rules modal must open for 07_desktop_custom_rules_modal.png",
                )
                page.screenshot(path=str(out_dir / "07_desktop_custom_rules_modal.png"), full_page=False)
                session.assert_clean_runtime(self)

            for name in M5_MODAL_SCREENSHOTS:
                path = out_dir / name
                self.assertTrue(path.is_file() and path.stat().st_size > 1024, f"missing modal screenshot {name}")

            if configured_dir is not None:
                for name in BASELINE_SCREENSHOTS + M5_MODAL_SCREENSHOTS:
                    path = configured_dir / name
                    self.assertTrue(
                        path.is_file() and path.stat().st_size > 1024,
                        f"full 8/8 screenshot manifest incomplete: missing {name}",
                    )
                self.assertTrue((configured_dir / "design_rules_5_1_report.json").is_file())
        finally:
            if temp_ctx is not None:
                temp_ctx.cleanup()


if __name__ == "__main__":
    unittest.main()
