"""Tier 2: Boundary, accessibility (WCAG 2.1 / design-rules §5.1), and API validation tests."""

from __future__ import annotations

from contextlib import ExitStack
from pathlib import Path
import unittest

if __package__:
    from . import harness
else:
    import harness

_STACK: ExitStack | None = None
_BASE_URL: str = ""
_CONFIG: harness.E2EConfig | None = None
_BROWSER: harness.BrowserSession | None = None

_TOUCH_TARGET_PROBE_JS = """() => {
  const selector = 'button, a[href], input:not([type="hidden"]), select, [role="button"], [role="tab"]';
  const results = [];
  for (const el of document.querySelectorAll(selector)) {
    if (el.hasAttribute('disabled') || el.getAttribute('aria-hidden') === 'true') continue;
    let hidden = false;
    let cur = el;
    while (cur && cur.nodeType === Node.ELEMENT_NODE) {
      const st = getComputedStyle(cur);
      if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) === 0) {
        hidden = true;
        break;
      }
      cur = cur.parentElement;
    }
    if (hidden) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) continue;
    results.push({
      tag: el.tagName.toLowerCase(),
      id: el.id || '',
      testid: el.getAttribute('data-testid') || '',
      text: (el.textContent || el.getAttribute('aria-label') || '').trim().slice(0, 32),
      widthPx: r.width,
      heightPx: r.height,
    });
  }
  return results;
}"""

_REDUCED_MOTION_PROBE_JS = """() => {
  function parseMaxSeconds(raw) {
    if (!raw) return 0;
    let maxVal = 0;
    for (const part of raw.split(',')) {
      const s = part.trim().toLowerCase();
      if (s.endsWith('ms')) {
        maxVal = Math.max(maxVal, parseFloat(s.slice(0, -2)) / 1000);
      } else if (s.endsWith('s')) {
        maxVal = Math.max(maxVal, parseFloat(s.slice(0, -1)));
      }
    }
    return Number.isFinite(maxVal) ? maxVal : 0;
  }

  const offenders = [];
  let checked = 0;
  let maxTransitionSec = 0;
  let maxAnimationSec = 0;

  for (const el of document.querySelectorAll('*')) {
    const st = getComputedStyle(el);
    if (st.display === 'none' || st.visibility === 'hidden') continue;
    const rect = el.getBoundingClientRect();
    if (rect.width < 1 || rect.height < 1) continue;
    checked += 1;

    const transSec = parseMaxSeconds(st.transitionDuration);
    const animSec = st.animationName === 'none' ? 0 : parseMaxSeconds(st.animationDuration);
    maxTransitionSec = Math.max(maxTransitionSec, transSec);
    maxAnimationSec = Math.max(maxAnimationSec, animSec);

    if (transSec > 0.01 || animSec > 0.01) {
      offenders.push({
        tag: el.tagName.toLowerCase(),
        id: el.id || '',
        className: typeof el.className === 'string' ? el.className : '',
        transitionDurationSec: transSec,
        animationDurationSec: animSec,
        animationName: st.animationName,
      });
    }
  }
  return {
    matchesMedia: window.matchMedia('(prefers-reduced-motion: reduce)').matches,
    checkedCount: checked,
    maxTransitionSec,
    maxAnimationSec,
    offenders,
  };
}"""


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


class Tier2BoundaryTests(unittest.TestCase):
    """17 boundary tests spanning viewports, contrast, motion, API bounds, reset guard, and seeds."""

    def _verify_viewport_layout(
        self,
        *,
        label: str,
        viewport: tuple[int, int],
        min_unique_rgba: int,
    ) -> None:
        with _browser().open_page(viewport=viewport) as session:
            boot = harness.boot_blockheads(
                session,
                _BASE_URL,
                seed=42,
                timeout_ms=_boot_timeout_ms(),
            )
            page = session.page
            layout = page.evaluate(
                "() => ({ scrollWidthPx: document.documentElement.scrollWidth, clientWidthPx: document.documentElement.clientWidth })"
            )
            self.assertLessEqual(
                layout["scrollWidthPx"],
                layout["clientWidthPx"],
                f"horizontal overflow at {label} ({viewport}): {layout}",
            )

            canvas_box = harness.seam(page, "bh-canvas", "#bhCanvas").bounding_box()
            self.assertIsNotNone(canvas_box, f"canvas missing bounding box at {label}")
            assert canvas_box is not None
            self.assertGreaterEqual(canvas_box["width"], 300.0)
            self.assertGreaterEqual(canvas_box["height"], 200.0)

            img = harness.capture_canvas_image(page)
            unique_rgba = harness.count_unique_rgba(img)
            self.assertGreaterEqual(
                unique_rgba,
                min_unique_rgba,
                f"non-blank canvas check failed at {label}: unique_rgba={unique_rgba} < {min_unique_rgba}",
            )

            harness.record_design_rules_metrics(
                _screenshots_dir(),
                f"viewport_{label}",
                {
                    "viewportPx": {"width": viewport[0], "height": viewport[1]},
                    "scrollWidthPx": layout["scrollWidthPx"],
                    "clientWidthPx": layout["clientWidthPx"],
                    "canvasBoxPx": {
                        "width": round(canvas_box["width"], 1),
                        "height": round(canvas_box["height"], 1),
                    },
                    "uniqueRgbaColors": unique_rgba,
                    "backend": boot.backend_badge,
                    "bootDurationSec": round(boot.boot_ms / 1000.0, 3),
                },
            )
            session.assert_clean_runtime(self)

    # ------------------------------------------------------------------
    # EXPECTED_PASS_NOW (11 baseline tests)
    # ------------------------------------------------------------------

    def test_t2_1a_viewport_desktop_1280x720_no_overflow_and_canvas(self) -> None:
        self._verify_viewport_layout(label="desktop_1280x720", viewport=(1280, 720), min_unique_rgba=100)

    def test_t2_1b_viewport_tablet_768x1024_no_overflow_and_canvas(self) -> None:
        self._verify_viewport_layout(label="tablet_768x1024", viewport=(768, 1024), min_unique_rgba=100)

    def test_t2_1c_viewport_mobile_390x844_no_overflow_and_canvas(self) -> None:
        self._verify_viewport_layout(label="mobile_390x844", viewport=(390, 844), min_unique_rgba=64)

    def test_t2_3_wcag21_srgb_contrast_hud_and_controls(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            report = harness.audit_page_contrast(session.page)
            harness.record_design_rules_metrics(_screenshots_dir(), "wcag21_srgb_contrast", report)

            self.assertGreaterEqual(
                report["checkedCount"],
                10,
                f"contrast audit evaluated too few elements: {report}",
            )
            self.assertEqual(
                report["failures"],
                [],
                f"WCAG 2.1 sRGB contrast failures detected: {report['failures']}",
            )
            self.assertGreaterEqual(
                report["minNormalRatio"],
                4.5,
                f"minimum normal text contrast ratio below 4.5:1: {report['minNormalRatio']}",
            )
            session.assert_clean_runtime(self)

    def test_t2_4_reduced_motion_collapses_durations_and_renders(self) -> None:
        with _browser().open_page(viewport=(1280, 720), reduced_motion="reduce") as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            probe = session.page.evaluate(_REDUCED_MOTION_PROBE_JS)
            img = harness.capture_canvas_image(session.page)
            unique_rgba = harness.count_unique_rgba(img)

            harness.record_design_rules_metrics(
                _screenshots_dir(),
                "reduced_motion",
                {
                    "prefersReducedMotionMatches": probe["matchesMedia"],
                    "checkedElements": probe["checkedCount"],
                    "maxTransitionDurationSec": round(probe["maxTransitionSec"], 4),
                    "maxAnimationDurationSec": round(probe["maxAnimationSec"], 4),
                    "uniqueRgbaColors": unique_rgba,
                },
            )

            self.assertTrue(probe["matchesMedia"], "prefers-reduced-motion media query did not match")
            self.assertEqual(
                probe["offenders"],
                [],
                f"visible elements retain >0.01s motion under reduced-motion: {probe['offenders'][:5]}",
            )
            self.assertGreaterEqual(unique_rgba, 100, "canvas failed to render under reduced-motion")
            session.assert_clean_runtime(self)

    def test_t2_5a_api_scores_rejects_zero_days_survived(self) -> None:
        payload = harness.make_score_payload(nickname="T2ZeroDay", days_survived=0)
        resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t2_5a"),
        )
        self.assertEqual(resp.status, 400, f"expected 400 for daysSurvived=0, got {resp.status}: {resp.text()}")

    def test_t2_5b_api_scores_rejects_depth_above_v16_cap(self) -> None:
        payload = harness.make_score_payload(
            nickname="T2DeepCap",
            days_survived=5,
            deepest_depth=300,
        )
        resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t2_5b"),
        )
        self.assertEqual(resp.status, 400, f"expected 400 for deepestDepth=300, got {resp.status}: {resp.text()}")

    def test_t2_5c_api_scores_rejects_bench_tier_above_v16_cap(self) -> None:
        payload = harness.make_score_payload(
            nickname="T2BenchCap",
            days_survived=5,
            bench_tier=12,
        )
        resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t2_5c"),
        )
        self.assertEqual(resp.status, 400, f"expected 400 for benchTier=12, got {resp.status}: {resp.text()}")

    def test_t2_5e1_api_scores_accepts_baseline_valid_boundary_run(self) -> None:
        payload = harness.make_score_payload(
            nickname="T2BaseBound",
            days_survived=10,
            blocks_mined=500,
            ores_smelted=20,
            items_crafted=25,
            deepest_depth=96,
            mobs_defeated=5,
            bench_tier=5,
        )
        resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t2_5e1"),
        )
        self.assertEqual(resp.status, 201, f"expected 201 for valid baseline boundary run, got {resp.status}: {resp.text()}")
        data = resp.json()
        self.assertGreater(data["entry"]["score"], 0)
        self.assertEqual(data["entry"]["nickname"], "T2BaseBound")

    def test_t2_5f_api_scores_rejects_malformed_and_oversized_json(self) -> None:
        malformed = harness.http_post_raw(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            b"{not-valid-json",
            headers=harness.synthetic_ip_headers("t2_5f_malformed"),
        )
        self.assertIn(
            malformed.status,
            (400, 422),
            f"expected 400/422 for malformed JSON, got {malformed.status}",
        )

        oversized_body = ('{"nickname":"' + ("A" * 12_000) + '","daysSurvived":1}').encode("utf-8")
        oversized = harness.http_post_raw(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            oversized_body,
            headers=harness.synthetic_ip_headers("t2_5f_oversized"),
        )
        self.assertIn(
            oversized.status,
            (400, 413),
            f"expected 413/400 for >8 KiB payload, got {oversized.status}",
        )

    def test_t2_8_rapid_resize_and_zoom_boundary_stability(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            zoom_in = page.locator('[data-testid="bh-zoom-in"], #bhZoomInBtn').first
            zoom_out = page.locator('[data-testid="bh-zoom-out"], #bhZoomOutBtn').first

            for width, height in ((768, 1024), (390, 844), (1024, 768), (1280, 720)):
                page.set_viewport_size({"width": width, "height": height})
                harness.wait_frames(page, 2)
                if zoom_in.count() > 0 and zoom_in.is_visible():
                    for _ in range(4):
                        zoom_in.click()
                if zoom_out.count() > 0 and zoom_out.is_visible():
                    for _ in range(5):
                        zoom_out.click()
                harness.wait_frames(page, 2)

            overflow = page.evaluate(
                "() => ({ scrollWidth: document.documentElement.scrollWidth, clientWidth: document.documentElement.clientWidth })"
            )
            self.assertLessEqual(overflow["scrollWidth"], overflow["clientWidth"])

            img = harness.capture_canvas_image(page)
            self.assertGreaterEqual(
                harness.count_unique_rgba(img),
                100,
                "canvas became blank after rapid resize + zoom stress",
            )
            session.assert_clean_runtime(self)

    # ------------------------------------------------------------------
    # EXPECTED_CLEAN_ASSERTION_FAIL_PRE_M5 (6 v1.6.x tests)
    # ------------------------------------------------------------------

    def test_t2_2_touch_target_sizing_across_viewports(self) -> None:
        checks = (
            ("desktop_1280x720", (1280, 720), 40.0),
            ("tablet_768x1024", (768, 1024), 43.5),
            ("mobile_390x844", (390, 844), 43.5),
        )
        summary: dict[str, dict[str, object]] = {}
        all_offenders: list[str] = []

        for label, viewport, min_px in checks:
            with _browser().open_page(viewport=viewport) as session:
                harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
                targets = session.page.evaluate(_TOUCH_TARGET_PROBE_JS)
                self.assertGreater(len(targets), 0, f"no interactive controls found at {label}")

                min_w = min(t["widthPx"] for t in targets)
                min_h = min(t["heightPx"] for t in targets)
                offenders = [
                    t for t in targets if t["widthPx"] < min_px or t["heightPx"] < min_px
                ]
                summary[label] = {
                    "requiredMinPx": min_px,
                    "controlCount": len(targets),
                    "observedMinWidthPx": round(min_w, 1),
                    "observedMinHeightPx": round(min_h, 1),
                    "offenderCount": len(offenders),
                }
                for item in offenders[:6]:
                    ident = item["testid"] or item["id"] or item["text"] or item["tag"]
                    all_offenders.append(
                        f"{label}:{ident}({item['widthPx']:.1f}x{item['heightPx']:.1f}px < {min_px}px)"
                    )

        harness.record_design_rules_metrics(_screenshots_dir(), "touch_targets", summary)
        self.assertEqual(
            all_offenders,
            [],
            f"design-rules §3.3 touch target sizing violations: {all_offenders}",
        )

    def test_t2_3b_colour_independent_stat_readouts_and_m5_testid_seams(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            stats = session.page.locator('[data-testid^="bh-stat-"]')
            count = stats.count()
            self.assertGreaterEqual(
                count,
                5,
                f"M5 requires >=5 colour-independent [data-testid^='bh-stat-'] elements, found {count}",
            )
            for idx in range(count):
                el = stats.nth(idx)
                if not el.is_visible():
                    continue
                testid = el.get_attribute("data-testid")
                text = (el.inner_text() or "").strip()
                aria_label = (el.get_attribute("aria-label") or "").strip()
                aria_now = el.get_attribute("aria-valuenow")
                self.assertTrue(
                    bool(text or aria_label),
                    f"{testid} must carry non-colour Korean text or aria-label",
                )
                self.assertTrue(
                    any(ch.isdigit() for ch in text) or aria_now is not None,
                    f"{testid} must expose numeric or aria-valuenow readout alongside fill bar",
                )

    def test_t2_5d_api_scores_rejects_custom_rules_enabled_true(self) -> None:
        payload = harness.make_score_payload(
            nickname="T2CustomNo",
            days_survived=8,
            blocks_mined=100,
            ores_smelted=5,
            items_crafted=8,
            deepest_depth=25,
            mobs_defeated=2,
            bench_tier=3,
            custom_rules_enabled=True,
        )
        resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t2_5d"),
        )
        self.assertEqual(
            resp.status,
            400,
            f"Custom Rules run (customRulesEnabled=true) must be rejected with 400, got {resp.status}",
        )
        self.assertTrue(
            "custom" in resp.text().lower() or "unranked" in resp.text().lower(),
            f"expected custom/unranked explanation in 400 error body, got {resp.text()!r}",
        )

    def test_t2_5e2_api_scores_accepts_v16_extended_valid_boundary_run(self) -> None:
        payload = harness.make_score_payload(
            nickname="T2V16Bound",
            days_survived=25,
            blocks_mined=1000,
            ores_smelted=50,
            items_crafted=60,
            deepest_depth=200,
            mobs_defeated=15,
            bench_tier=10,
            custom_rules_enabled=False,
        )
        resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t2_5e2"),
        )
        self.assertEqual(
            resp.status,
            201,
            f"v1.6.x extended valid boundary run (depth=200, benchTier=10) must return 201, got {resp.status}: {resp.text()}",
        )
        self.assertGreater(resp.json()["entry"]["score"], 0)

    def test_t2_6_new_world_destructive_reset_confirmation_guard(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            new_world_btn = harness.seam(page, "bh-new-world-btn", "#bhNewWorldBtn")
            self.assertTrue(harness.is_visible_within(new_world_btn, timeout_ms=1000))

            # Exercise an observable world interaction and snapshot pre-reset HUD + storage.
            canvas = harness.seam(page, "bh-canvas", "#bhCanvas")
            box = canvas.bounding_box()
            self.assertIsNotNone(box)
            assert box is not None
            page.mouse.click(box["x"] + box["width"] * 0.65, box["y"] + box["height"] * 0.55)
            page.wait_for_timeout(300)
            harness.wait_frames(page, 2)

            time_before = (harness.seam(page, "bh-time-meta", "#bhTimeMeta").text_content() or "").strip()
            inv_before = harness.seam(page, "bh-inventory", "#bhInventoryList").inner_text()
            storage_before = page.evaluate("() => Object.fromEntries(Object.entries(window.localStorage))")

            new_world_btn.click()
            confirm_btn = harness.seam(page, "bh-confirm-reset-btn")
            self.assertTrue(
                harness.is_visible_within(confirm_btn, timeout_ms=1500),
                "New World must display destructive reset confirmation [data-testid='bh-confirm-reset-btn'] before wiping save",
            )

            # Cancel/dismiss first and verify world/HUD/storage state is preserved.
            cancel_btn = harness.seam(page, "bh-cancel-reset-btn")
            if harness.is_visible_within(cancel_btn, timeout_ms=400):
                cancel_btn.click()
            else:
                page.keyboard.press("Escape")
            harness.wait_frames(page, 2)
            self.assertFalse(
                confirm_btn.is_visible(),
                "cancelling New World reset must dismiss [data-testid='bh-confirm-reset-btn']",
            )
            inv_after_cancel = harness.seam(page, "bh-inventory", "#bhInventoryList").inner_text()
            time_after_cancel = (harness.seam(page, "bh-time-meta", "#bhTimeMeta").text_content() or "").strip()
            storage_after_cancel = page.evaluate(
                "() => Object.fromEntries(Object.entries(window.localStorage))"
            )
            self.assertEqual(
                inv_after_cancel,
                inv_before,
                "cancelling New World confirmation must preserve inventory state",
            )
            self.assertTrue(
                bool(time_after_cancel),
                f"cancelling New World confirmation cleared time readout (before={time_before!r})",
            )
            for key, val in storage_before.items():
                self.assertIn(
                    key,
                    storage_after_cancel,
                    f"cancelling New World confirmation prematurely deleted localStorage key {key!r}",
                )
                self.assertEqual(
                    storage_after_cancel[key],
                    val,
                    f"cancelling New World confirmation mutated localStorage key {key!r}",
                )

            # Re-open confirmation and confirm destructive reset to a fresh Day 1 world.
            new_world_btn.click()
            self.assertTrue(
                harness.is_visible_within(confirm_btn, timeout_ms=1500),
                "re-clicking bh-new-world-btn must show [data-testid='bh-confirm-reset-btn']",
            )
            confirm_btn.click()
            harness.wait_frames(page, 4)

            time_after_reset = (harness.seam(page, "bh-time-meta", "#bhTimeMeta").text_content() or "").strip()
            self.assertIn(
                "1일차",
                time_after_reset,
                f"confirming New World reset must return to Day 1 fresh state, got {time_after_reset!r}",
            )
            reset_img = harness.capture_canvas_image(page)
            self.assertGreaterEqual(
                harness.count_unique_rgba(reset_img),
                100,
                "canvas must render a non-blank fresh world after confirming New World reset",
            )
            session.assert_clean_runtime(self)

    def test_t2_7_deterministic_seed_query_same_vs_different_worlds(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as s_a:
            harness.boot_blockheads(s_a, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            img_a = harness.capture_canvas_image(s_a.page)

        with _browser().open_page(viewport=(1280, 720)) as s_b:
            harness.boot_blockheads(s_b, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            img_b = harness.capture_canvas_image(s_b.page)

        with _browser().open_page(viewport=(1280, 720)) as s_c:
            harness.boot_blockheads(s_c, _BASE_URL, seed=99999, timeout_ms=_boot_timeout_ms())
            img_c = harness.capture_canvas_image(s_c.page)

        same_seed_diff = harness.compute_mean_abs_pixel_diff(img_a, img_b)
        diff_seed_diff = harness.compute_mean_abs_pixel_diff(img_a, img_c)
        self.assertLessEqual(
            same_seed_diff,
            2.5,
            f"two fresh ?seed=42 boots diverged (mean pixel diff={same_seed_diff:.2f}); ?seed query is not deterministic",
        )
        self.assertGreaterEqual(
            diff_seed_diff,
            3.0,
            f"?seed=42 and ?seed=99999 rendered nearly identical scenes (mean pixel diff={diff_seed_diff:.2f})",
        )


if __name__ == "__main__":
    unittest.main()
