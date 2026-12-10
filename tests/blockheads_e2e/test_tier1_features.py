"""Tier 1: Feature Coverage opaque-box E2E tests for Blockheads Classic (v1.6.x)."""

from __future__ import annotations

from collections import deque
from contextlib import ExitStack
import re
import unittest

if __package__:
    from . import harness
else:
    import harness

_STACK: ExitStack | None = None
_BASE_URL: str = ""
_CONFIG: harness.E2EConfig | None = None
_BROWSER: harness.BrowserSession | None = None

# Explicit v1.7.x and In-App Purchase exclusion boundary (X1-X9).
FORBIDDEN_V17_AND_IAP_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("yak", re.compile(r"\byaks?\b", re.IGNORECASE)),
    ("plaster", re.compile(r"\bplaster\b", re.IGNORECASE)),
    ("expert mode", re.compile(r"\bexpert mode\b", re.IGNORECASE)),
    ("pizza oven", re.compile(r"\bpizza ovens?\b", re.IGNORECASE)),
    ("rainbow cake", re.compile(r"\brainbow cakes?\b", re.IGNORECASE)),
    ("shark riding", re.compile(r"\bshark riding\b", re.IGNORECASE)),
    ("feeder chest", re.compile(r"\bfeeder chests?\b", re.IGNORECASE)),
    ("gem shard", re.compile(r"\bgem shards?\b", re.IGNORECASE)),
    ("rainbow essence", re.compile(r"\brainbow essence\b", re.IGNORECASE)),
    ("in-app purchase", re.compile(r"\bin-app purchases?\b", re.IGNORECASE)),
    ("buy time crystals", re.compile(r"\bbuy time crystals\b", re.IGNORECASE)),
    ("야크", re.compile(r"(?<![가-힣])야크")),
    ("익스퍼트 모드", re.compile(r"익스퍼트 모드")),
    ("피자 오븐", re.compile(r"피자 오븐")),
    ("레인보우 케이크", re.compile(r"레인보우 케이크")),
    ("상어 타기", re.compile(r"상어 타기")),
    ("피더 상자", re.compile(r"피더 상자")),
    ("젬 샤드", re.compile(r"젬 샤드")),
    ("무지개 에센스", re.compile(r"무지개 에센스")),
    ("플라스터", re.compile(r"플라스터")),
    ("인앱 결제", re.compile(r"인앱 결제")),
    ("광고 시청", re.compile(r"광고 시청")),
)

V16_HUB_COPY_MARKERS: tuple[str, ...] = (
    "v1.6",
    "멀티",
    "제트팩",
    "전기",
    "기차",
    "커스텀",
    "하늘섬",
    "부유섬",
    "바다",
    "트레이드",
    "미니맵",
)

_ASSET_PATH_RE = re.compile(r"/assets/[a-zA-Z0-9._-]+\.(?:css|js|wasm)")
_JS_ASSET_PATH_RE = re.compile(r"/assets/[A-Za-z0-9._-]+\.js")
_WARP_COST_OR_CAP_RE = re.compile(r"(\d|TC|크리스탈|비용|최대)", re.IGNORECASE)


def _find_forbidden_v17_terms(source_name: str, content: str) -> list[str]:
    violations: list[str] = []
    for label, pattern in FORBIDDEN_V17_AND_IAP_PATTERNS:
        if pattern.search(content):
            violations.append(f"{source_name}: forbidden term {label!r}")
    return violations


def _snapshot_control_and_hud(page: harness.Page, btn: harness.Locator) -> dict[str, object]:
    btn_state = btn.evaluate(
        """(el) => ({
            ariaPressed: el.getAttribute('aria-pressed'),
            dataActive: el.getAttribute('data-active'),
            isActiveClass: el.classList.contains('active'),
            text: (el.innerText || el.textContent || '').trim(),
        })"""
    )
    toast_loc = page.locator('[data-testid="bh-toast"], #bhToast').first
    return {
        "button": btn_state,
        "toast": (toast_loc.text_content() or "").strip() if toast_loc.count() > 0 else "",
    }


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


class Tier1FeatureTests(unittest.TestCase):
    """20 opaque-box feature tests covering HTTP DAG, WASM boot, HUD, modals, Hub, and API."""

    # ------------------------------------------------------------------
    # EXPECTED_PASS_NOW (7 baseline tests)
    # ------------------------------------------------------------------

    def test_t1_http_01_core_asset_dag_compression_and_etag_304(self) -> None:
        html_resp = harness.http_get(_BASE_URL, "/blockheads")
        self.assertEqual(html_resp.status, 200)
        self.assertIn("text/html", html_resp.header("content-type", ""))
        self.assertIn("no-cache", html_resp.header("cache-control", ""))
        html_etag = html_resp.header("etag")
        self.assertTrue(html_etag, "GET /blockheads must include an ETag header")

        revalidate_html = harness.http_get(_BASE_URL, "/blockheads", if_none_match=html_etag)
        self.assertEqual(revalidate_html.status, 304)

        alias_resp = harness.http_get(_BASE_URL, "/games/blockheads")
        self.assertEqual(alias_resp.status, 200)
        self.assertIn("text/html", alias_resp.header("content-type", ""))

        html_text = html_resp.text()
        linked_assets = sorted(set(_ASSET_PATH_RE.findall(html_text)))
        css_paths = [p for p in linked_assets if p.endswith(".css")]
        js_paths = [p for p in linked_assets if p.endswith(".js")]
        self.assertTrue(css_paths, f"expected fingerprinted CSS in /blockheads HTML, found {linked_assets}")
        self.assertTrue(js_paths, f"expected fingerprinted JS in /blockheads HTML, found {linked_assets}")

        for asset_path in css_paths + js_paths:
            resp = harness.http_get(_BASE_URL, asset_path)
            self.assertEqual(resp.status, 200, f"failed to fetch {asset_path}")
            self.assertIn("immutable", resp.header("cache-control", ""), asset_path)
            etag = resp.header("etag")
            self.assertTrue(etag, f"missing ETag on {asset_path}")
            not_mod = harness.http_get(_BASE_URL, asset_path, if_none_match=etag)
            self.assertEqual(not_mod.status, 304, f"expected 304 for {asset_path}")

        bh_js_path = next((p for p in js_paths if "blockheads" in p), js_paths[0])
        bh_js_text = harness.http_get(_BASE_URL, bh_js_path).text()
        wasm_glue_matches = [
            p for p in _ASSET_PATH_RE.findall(bh_js_text) if "wasm" in p and p.endswith(".js")
        ]
        self.assertTrue(
            wasm_glue_matches,
            f"expected fingerprinted wasm glue JS import in {bh_js_path}",
        )

        wasm_glue_resp = harness.http_get(_BASE_URL, wasm_glue_matches[0])
        self.assertEqual(wasm_glue_resp.status, 200)
        self.assertIn("immutable", wasm_glue_resp.header("cache-control", ""))

        wasm_bin_matches = [
            p for p in _ASSET_PATH_RE.findall(wasm_glue_resp.text()) if p.endswith(".wasm")
        ]
        self.assertTrue(
            wasm_bin_matches,
            f"expected fingerprinted .wasm binary reference in {wasm_glue_matches[0]}",
        )
        wasm_path = wasm_bin_matches[0]

        wasm_raw = harness.http_get(_BASE_URL, wasm_path, accept_encoding="identity")
        self.assertEqual(wasm_raw.status, 200)
        self.assertIn("application/wasm", wasm_raw.header("content-type", ""))
        self.assertIn("immutable", wasm_raw.header("cache-control", ""))
        self.assertTrue(
            wasm_raw.body.startswith(b"\x00asm"),
            "fingerprinted WASM asset must begin with the WebAssembly magic header",
        )

        wasm_compressed = harness.http_get(
            _BASE_URL,
            wasm_path,
            accept_encoding="br, gzip",
            timeout=30.0,
        )
        self.assertEqual(wasm_compressed.status, 200)
        encoding = (wasm_compressed.header("content-encoding") or "").strip().lower()
        self.assertIn(
            encoding,
            ("br", "gzip"),
            f"expected br or gzip compression for {wasm_path}, got {encoding!r}",
        )
        self.assertLess(
            len(wasm_compressed.body),
            len(wasm_raw.body),
            "compressed WASM transfer must be strictly smaller than identity bytes",
        )

    def test_t1_boot_01_live_wasm_webgl2_boot_and_error_hygiene(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            boot = harness.boot_blockheads(
                session,
                _BASE_URL,
                seed=42,
                timeout_ms=_boot_timeout_ms(),
            )
            self.assertTrue(
                boot.backend_badge.startswith("wgpu · "),
                f"expected wgpu backend badge, got {boot.backend_badge!r}",
            )
            canvas_loc = harness.seam(session.page, "bh-canvas", "#bhCanvas")
            self.assertTrue(canvas_loc.is_visible(), "game canvas must be visible after boot")
            dims = canvas_loc.evaluate("(el) => ({ w: el.width, h: el.height })")
            self.assertGreaterEqual(dims["w"], 300)
            self.assertGreaterEqual(dims["h"], 200)
            session.assert_clean_runtime(self)

    def test_t1_canvas_01_non_blank_gpu_canvas_and_sky_terrain_separation(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            img = harness.capture_canvas_image(session.page)
            self.assertGreaterEqual(img.width, 300)
            self.assertGreaterEqual(img.height, 200)

            unique_rgba = harness.count_unique_rgba(img)
            self.assertGreaterEqual(
                unique_rgba,
                100,
                f"expected non-blank 2.5D GPU scene (>=100 RGBA colors), observed {unique_rgba}",
            )
            non_dark = harness.fraction_non_dark_pixels(img, threshold=24)
            self.assertGreaterEqual(
                non_dark,
                0.35,
                f"canvas appears mostly dark/blank (non-dark fraction={non_dark:.3f})",
            )

            sky_luma = harness.band_mean_luminance(img, 0.02, 0.25)
            terrain_luma = harness.band_mean_luminance(img, 0.65, 0.96)
            self.assertGreaterEqual(
                abs(sky_luma - terrain_luma),
                12.0,
                f"expected clear vertical sky/terrain separation (sky={sky_luma:.1f}, terrain={terrain_luma:.1f})",
            )
            terrain_stddev = harness.band_luma_stddev(img, 0.50, 0.95)
            self.assertGreaterEqual(
                terrain_stddev,
                6.0,
                f"terrain region lacks visible texture detail (stddev={terrain_stddev:.2f})",
            )
            session.assert_clean_runtime(self)

    def test_t1_hud_01_korean_shell_and_responsive_zero_overflow(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            lang = page.locator("html").get_attribute("lang")
            self.assertEqual(lang, "ko")
            heading = (page.locator("h1").first.text_content() or "").strip()
            self.assertIn("블록헤즈", heading)

            body_text = page.locator("body").inner_text()
            for label in ("체력", "허기", "기력", "행복", "체온"):
                self.assertIn(label, body_text, f"missing Korean stat label {label!r}")

            time_meta = (harness.seam(page, "bh-time-meta", "#bhTimeMeta").text_content() or "").strip()
            self.assertIn("일차", time_meta, f"expected Korean day readout in time meta, got {time_meta!r}")

            overflow = page.evaluate(
                "() => ({ scrollWidth: document.documentElement.scrollWidth, clientWidth: document.documentElement.clientWidth })"
            )
            self.assertLessEqual(
                overflow["scrollWidth"],
                overflow["clientWidth"],
                f"horizontal overflow detected at 1280x720: {overflow}",
            )
            session.assert_clean_runtime(self)

    def test_t1_hub_01_hub_page_blockheads_card_and_navigation(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            page = harness.goto_page(session, f"{_BASE_URL}/", timeout_ms=_boot_timeout_ms())
            card = page.locator('a.game-card[href="/blockheads"]').first
            self.assertTrue(
                harness.is_visible_within(card, 3000),
                "Hub page must show a visible Blockheads game card linking to /blockheads",
            )
            self.assertIn("블록헤즈", (card.text_content() or ""))

            thumb_img = harness.capture_canvas_image(page, selector="#thumbBlockheads")
            self.assertGreaterEqual(
                harness.count_unique_rgba(thumb_img),
                8,
                "Hub Blockheads thumbnail canvas must render non-blank pixel art",
            )

            card.click()
            page.wait_for_url("**/blockheads*", timeout=5000)
            badge = harness.seam(page, "bh-backend-badge", "#bhBackendBadge")
            overlay = harness.seam(page, "bh-overlay-msg", "#bhOverlayMsg")
            page.wait_for_function(
                """() => {
                    const b = document.querySelector('[data-testid="bh-backend-badge"], #bhBackendBadge');
                    const o = document.querySelector('[data-testid="bh-overlay-msg"], #bhOverlayMsg');
                    const text = b ? b.textContent.trim() : '';
                    const hidden = !o || getComputedStyle(o).display === 'none';
                    return text.startsWith('wgpu · ') && hidden;
                }""",
                timeout=_boot_timeout_ms(),
            )
            self.assertTrue((badge.text_content() or "").strip().startswith("wgpu · "))
            self.assertFalse(overlay.is_visible())
            session.assert_clean_runtime(self)

    def test_t1_api_01_hub_summary_leaderboard_and_baseline_score_roundtrip(self) -> None:
        summary_resp = harness.http_get(_BASE_URL, "/api/hub/summary")
        self.assertEqual(summary_resp.status, 200)
        summary = summary_resp.json()
        bh_games = [g for g in summary.get("games", []) if g.get("gameId") == "blockheads"]
        self.assertEqual(len(bh_games), 1, f"expected blockheads in /api/hub/summary, got {summary}")

        lb_before = harness.http_get(_BASE_URL, "/api/arcade/blockheads/leaderboard?limit=10")
        self.assertEqual(lb_before.status, 200)
        lb_before_json = lb_before.json()
        self.assertEqual(lb_before_json.get("gameId"), "blockheads")
        self.assertIsInstance(lb_before_json.get("leaderboard"), list)

        nick = "T1ApiBase"
        payload = harness.make_score_payload(
            nickname=nick,
            days_survived=5,
            blocks_mined=80,
            ores_smelted=6,
            items_crafted=7,
            deepest_depth=20,
            mobs_defeated=2,
            bench_tier=2,
        )
        post_resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            payload,
            headers=harness.synthetic_ip_headers("t1_api_01"),
        )
        self.assertEqual(post_resp.status, 201, f"expected 201 Created, got {post_resp.status}: {post_resp.text()}")
        posted = post_resp.json()
        entry = posted["entry"]
        self.assertEqual(entry["nickname"], nick)
        self.assertGreater(entry["score"], 0)
        self.assertGreaterEqual(int(entry["rank"]), 1)

        lb_after_resp = harness.http_get(_BASE_URL, "/api/arcade/blockheads/leaderboard?limit=50")
        self.assertEqual(lb_after_resp.status, 200)
        lb_after = lb_after_resp.json()
        nicks = [row["nickname"] for row in lb_after["leaderboard"]]
        if int(entry["rank"]) <= 50:
            self.assertIn(nick, nicks, f"submitted score for {nick!r} missing from leaderboard {nicks}")

    def test_t1_excl_01_zero_v17_and_iap_copy_or_endpoints(self) -> None:
        corpus_parts: list[tuple[str, str]] = []
        js_queue: deque[str] = deque()
        visited_js: set[str] = set()

        for page_path in ("/", "/blockheads"):
            resp = harness.http_get(_BASE_URL, page_path)
            self.assertEqual(resp.status, 200)
            text = resp.text()
            corpus_parts.append((page_path, text))

            for asset_path in sorted(set(_JS_ASSET_PATH_RE.findall(text))):
                if asset_path not in visited_js:
                    visited_js.add(asset_path)
                    js_queue.append(asset_path)

        for optional_js in ("/games/blockheads/locale_ko.js", "/games/blockheads/storage.js"):
            if optional_js not in visited_js:
                opt_resp = harness.http_get(_BASE_URL, optional_js)
                if opt_resp.status == 200:
                    visited_js.add(optional_js)
                    opt_text = opt_resp.text()
                    corpus_parts.append((optional_js, opt_text))
                    for child_js in sorted(set(_JS_ASSET_PATH_RE.findall(opt_text))):
                        if child_js not in visited_js:
                            visited_js.add(child_js)
                            js_queue.append(child_js)

        while js_queue:
            asset_path = js_queue.popleft()
            js_resp = harness.http_get(_BASE_URL, asset_path)
            if js_resp.status != 200:
                continue
            js_text = js_resp.text()
            corpus_parts.append((asset_path, js_text))
            for child_js in sorted(set(_JS_ASSET_PATH_RE.findall(js_text))):
                if child_js not in visited_js:
                    visited_js.add(child_js)
                    js_queue.append(child_js)

        with _browser().open_page(viewport=(1280, 720)) as session:
            hub_page = harness.goto_page(session, f"{_BASE_URL}/", timeout_ms=_boot_timeout_ms())
            hub_page.wait_for_function(
                """() => {
                    const el = document.getElementById('hubOnlineText');
                    return el && !el.textContent.includes('확인 중');
                }""",
                timeout=5000,
            )
            hub_dom_text = session.page.evaluate("() => document.body.innerText || ''")
            corpus_parts.append(("DOM:/", hub_dom_text))
            session.assert_clean_runtime(self)

        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            bh_dom_text = session.page.evaluate("() => document.body.innerText || ''")
            corpus_parts.append(("DOM:/blockheads", bh_dom_text))
            session.assert_clean_runtime(self)

        violations: list[str] = []
        for source_name, content in corpus_parts:
            violations.extend(_find_forbidden_v17_terms(source_name, content))

        self.assertEqual(
            violations,
            [],
            f"v1.7.x / IAP exclusion boundary violated: {violations}",
        )

        self.assertEqual(harness.http_get(_BASE_URL, "/api/iap").status, 404)
        self.assertEqual(harness.http_get(_BASE_URL, "/api/arcade/blockheads/expert").status, 404)

    # ------------------------------------------------------------------
    # EXPECTED_CLEAN_ASSERTION_FAIL_PRE_M5 (13 v1.6.x tests)
    # ------------------------------------------------------------------

    def test_t1_http_02_m5_expanded_asset_dag_locale_and_storage(self) -> None:
        locale_resp = harness.http_get(_BASE_URL, "/games/blockheads/locale_ko.js")
        self.assertEqual(
            locale_resp.status,
            200,
            f"M5 asset DAG requires /games/blockheads/locale_ko.js (got HTTP {locale_resp.status})",
        )
        self.assertIn("javascript", locale_resp.header("content-type", ""))

        storage_resp = harness.http_get(_BASE_URL, "/games/blockheads/storage.js")
        self.assertEqual(
            storage_resp.status,
            200,
            f"M5 asset DAG requires /games/blockheads/storage.js (got HTTP {storage_resp.status})",
        )
        self.assertIn("javascript", storage_resp.header("content-type", ""))

        html = harness.http_get(_BASE_URL, "/blockheads").text()
        bh_js_paths = [p for p in _ASSET_PATH_RE.findall(html) if "blockheads" in p and p.endswith(".js")]
        self.assertTrue(bh_js_paths, "expected fingerprinted blockheads.js entry")
        bh_js = harness.http_get(_BASE_URL, bh_js_paths[0]).text()
        fingerprinted_children = _ASSET_PATH_RE.findall(bh_js)
        self.assertTrue(
            any("locale" in p for p in fingerprinted_children),
            f"expected fingerprinted locale_ko module import in {bh_js_paths[0]}",
        )
        self.assertTrue(
            any("storage" in p for p in fingerprinted_children),
            f"expected fingerprinted storage module import in {bh_js_paths[0]}",
        )

    def test_t1_boot_02_stable_testid_shell_seams_and_seed_determinism(self) -> None:
        required_seams = (
            "bh-canvas",
            "bh-backend-badge",
            "bh-overlay-msg",
            "bh-time-meta",
            "bh-inventory",
            "bh-score-submit",
        )
        with _browser().open_page(viewport=(1280, 720)) as session_a:
            harness.boot_blockheads(session_a, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            missing = [
                tid
                for tid in required_seams
                if not harness.is_attached_within(harness.seam(session_a.page, tid), timeout_ms=500)
            ]
            self.assertEqual(
                missing,
                [],
                f"M5 stable data-testid seams missing from /blockheads DOM: {missing}",
            )
            img_a = harness.capture_canvas_image(session_a.page)

        with _browser().open_page(viewport=(1280, 720)) as session_b:
            harness.boot_blockheads(session_b, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            img_b = harness.capture_canvas_image(session_b.page)

        diff = harness.compute_mean_abs_pixel_diff(img_a, img_b)
        self.assertLessEqual(
            diff,
            3.0,
            f"expected deterministic ?seed=42 rendering across fresh sessions (mean pixel diff={diff:.2f})",
        )

    def test_t1_hud_02_v16_stat_bars_contract_and_colour_independence(self) -> None:
        primary_stats = (
            "bh-stat-health",
            "bh-stat-hunger",
            "bh-stat-energy",
            "bh-stat-happiness",
            "bh-stat-warmth",
        )
        contextual_stats = ("bh-stat-air", "bh-stat-fuel")

        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            missing_primary = [
                tid
                for tid in primary_stats
                if not harness.is_visible_within(harness.seam(page, tid), timeout_ms=600)
            ]
            self.assertEqual(
                missing_primary,
                [],
                f"M5 primary survival stat data-testid seams not visible: {missing_primary}",
            )
            missing_contextual = [
                tid
                for tid in contextual_stats
                if not harness.is_attached_within(harness.seam(page, tid), timeout_ms=600)
            ]
            self.assertEqual(
                missing_contextual,
                [],
                f"v1.6.x Air/Jetpack Fuel stat seams missing from DOM: {missing_contextual}",
            )

            for tid in primary_stats:
                el = harness.seam(page, tid)
                text = (el.inner_text() or "").strip()
                aria = (el.get_attribute("aria-label") or "").strip()
                self.assertTrue(
                    any(ch.isdigit() for ch in text) or el.get_attribute("aria-valuenow") is not None,
                    f"{tid} must expose numeric/ARIA readout for colour independence (text={text!r}, aria={aria!r})",
                )

    def test_t1_multi_bh_01_portrait_switcher_and_warp_control(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            switcher = harness.seam(page, "bh-bh-switcher")
            bh0_btn = harness.seam(page, "bh-bh-btn-0")
            warp_btn = harness.seam(page, "bh-warp-btn")
            self.assertTrue(
                harness.is_visible_within(switcher, timeout_ms=1000),
                "M5 multi-Blockhead portrait switcher [data-testid='bh-bh-switcher'] must be visible",
            )
            self.assertTrue(
                harness.is_visible_within(bh0_btn, timeout_ms=1000),
                "first Blockhead portrait button [data-testid='bh-bh-btn-0'] must be visible",
            )
            self.assertTrue(
                harness.is_visible_within(warp_btn, timeout_ms=1000),
                "Portal Warp button [data-testid='bh-warp-btn'] must be visible",
            )

            portrait_count = page.locator('[data-testid^="bh-bh-btn-"]').count()
            self.assertGreaterEqual(
                portrait_count,
                1,
                f"expected at least 1 Blockhead portrait button, found {portrait_count}",
            )
            self.assertLessEqual(
                portrait_count,
                5,
                f"v1.6.x multi-Blockhead roster cap is 5, found {portrait_count} portrait buttons",
            )

            bh0_active = bh0_btn.evaluate(
                """(el) => (
                    el.getAttribute('aria-pressed') === 'true'
                    || el.getAttribute('aria-current') === 'true'
                    || el.getAttribute('data-active') === 'true'
                    || el.classList.contains('active')
                )"""
            )
            self.assertTrue(
                bh0_active,
                "active Blockhead portrait [data-testid='bh-bh-btn-0'] must carry an explicit active indicator",
            )

            warp_info = warp_btn.evaluate(
                """(el) => {
                    const describedByIds = (el.getAttribute('aria-describedby') || '')
                        .trim()
                        .split(/\\s+/)
                        .filter(Boolean);
                    const describedBy = describedByIds
                        .map((id) => {
                            const target = document.getElementById(id);
                            return target ? (target.textContent || '').trim() : '';
                        })
                        .filter(Boolean)
                        .join(' ');
                    return {
                        isExplicitlyDisabled: Boolean(el.disabled) || el.getAttribute('aria-disabled') === 'true',
                        label: (el.innerText || el.getAttribute('aria-label') || '').trim(),
                        title: (el.getAttribute('title') || '').trim(),
                        ariaLabel: (el.getAttribute('aria-label') || '').trim(),
                        describedBy,
                    };
                }"""
            )
            self.assertTrue(
                bool(warp_info["label"]),
                f"bh-warp-btn must expose non-empty label/cost text: {warp_info}",
            )
            if warp_info["isExplicitlyDisabled"]:
                combined = " ".join(
                    part
                    for part in (
                        warp_info["label"],
                        warp_info["title"],
                        warp_info["ariaLabel"],
                        warp_info["describedBy"],
                    )
                    if part
                )
                self.assertRegex(
                    combined,
                    _WARP_COST_OR_CAP_RE,
                    f"disabled bh-warp-btn must explain warp cost or roster cap: {warp_info}",
                )
            session.assert_clean_runtime(self)

    def test_t1_controls_01_action_place_mode_toggles_and_touch_targets(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            action_btn = harness.seam(page, "bh-mode-action")
            place_btn = harness.seam(page, "bh-mode-place")
            self.assertTrue(
                harness.is_visible_within(action_btn, timeout_ms=1000),
                "M5 action mode seam [data-testid='bh-mode-action'] must be visible",
            )
            self.assertTrue(
                harness.is_visible_within(place_btn, timeout_ms=1000),
                "M5 place mode seam [data-testid='bh-mode-place'] must be visible",
            )

            place_btn.click()
            harness.wait_frames(page, 2)
            place_active = place_btn.evaluate(
                "(el) => el.classList.contains('active') || el.getAttribute('aria-selected') === 'true' || el.getAttribute('aria-pressed') === 'true'"
            )
            self.assertTrue(place_active, "clicking bh-mode-place must activate Place mode")

            action_btn.click()
            harness.wait_frames(page, 2)
            action_active = action_btn.evaluate(
                "(el) => el.classList.contains('active') || el.getAttribute('aria-selected') === 'true' || el.getAttribute('aria-pressed') === 'true'"
            )
            self.assertTrue(action_active, "clicking bh-mode-action must restore Action mode")

            for name, btn in (("bh-mode-action", action_btn), ("bh-mode-place", place_btn)):
                box = btn.bounding_box()
                self.assertIsNotNone(box, f"{name} missing bounding box")
                assert box is not None
                self.assertGreaterEqual(box["height"], 40.0, f"{name} height {box['height']:.1f}px < 40px")

    def test_t1_controls_02_sleep_and_meditate_controls(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            sleep_btn = harness.seam(page, "bh-sleep-btn")
            meditate_btn = harness.seam(page, "bh-meditate-btn")
            self.assertTrue(
                harness.is_visible_within(sleep_btn, timeout_ms=1000),
                "M5 sleep seam [data-testid='bh-sleep-btn'] must be visible",
            )
            self.assertTrue(
                harness.is_visible_within(meditate_btn, timeout_ms=1000),
                "M5 meditate seam [data-testid='bh-meditate-btn'] must be visible",
            )

            med_before = _snapshot_control_and_hud(page, meditate_btn)
            meditate_btn.click()
            harness.wait_frames(page, 3)
            med_after = _snapshot_control_and_hud(page, meditate_btn)
            self.assertNotEqual(
                med_after,
                med_before,
                f"clicking bh-meditate-btn produced no observable UI/HUD state change: {med_after}",
            )

            sleep_before = _snapshot_control_and_hud(page, sleep_btn)
            sleep_btn.click()
            harness.wait_frames(page, 3)
            sleep_after = _snapshot_control_and_hud(page, sleep_btn)
            self.assertNotEqual(
                sleep_after,
                sleep_before,
                f"clicking bh-sleep-btn produced no observable UI/HUD state change: {sleep_after}",
            )
            session.assert_clean_runtime(self)

    def test_t1_camera_01_drag_pan_and_wheel_zoom_pixel_delta(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            canvas_loc = harness.seam(page, "bh-canvas", "#bhCanvas")
            box = canvas_loc.bounding_box()
            self.assertIsNotNone(box)
            assert box is not None

            img_rest = harness.capture_canvas_image(page)
            start_x = box["x"] + box["width"] * 0.75
            end_x = box["x"] + box["width"] * 0.20
            drag_y = box["y"] + box["height"] * 0.20

            # Drag across open sky so a tap-only baseline cannot mask missing camera
            # drag-pan by walking the Blockhead toward a ground click.
            page.mouse.move(start_x, drag_y)
            page.mouse.down()
            page.mouse.move(end_x, drag_y, steps=12)
            page.mouse.up()
            harness.wait_frames(page, 3)

            img_panned = harness.capture_canvas_image(page)
            pan_diff = harness.compute_mean_abs_pixel_diff(img_rest, img_panned)

            queued_actions = harness.read_queue_count(page)
            self.assertEqual(
                queued_actions,
                0,
                f"camera drag-pan must NOT queue a tap action (observed queued_actions={queued_actions})",
            )
            self.assertGreaterEqual(
                pan_diff,
                5.0,
                f"camera drag-pan must visibly pan the rendered world (mean pixel diff={pan_diff:.2f})",
            )

            # Pan back by the opposite delta and confirm view returns near rest.
            page.mouse.move(end_x, drag_y)
            page.mouse.down()
            page.mouse.move(start_x, drag_y, steps=12)
            page.mouse.up()
            harness.wait_frames(page, 3)
            img_returned = harness.capture_canvas_image(page)
            return_diff = harness.compute_mean_abs_pixel_diff(img_rest, img_returned)
            self.assertLessEqual(
                return_diff,
                6.0,
                f"reversing camera drag-pan must restore original framing (diff={return_diff:.2f})",
            )

            page.mouse.move(box["x"] + box["width"] * 0.5, box["y"] + box["height"] * 0.5)
            page.mouse.wheel(0, -240)
            harness.wait_frames(page, 4)
            img_zoomed = harness.capture_canvas_image(page)
            zoom_diff = harness.compute_mean_abs_pixel_diff(img_returned, img_zoomed)
            self.assertGreaterEqual(
                zoom_diff,
                1.5,
                f"wheel zoom must visibly rescale the rendered world (mean pixel diff={zoom_diff:.2f})",
            )
            session.assert_clean_runtime(self)

    def test_t1_minimap_01_circular_fog_of_war_minimap_modal_and_canvas(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            minimap_btn = harness.seam(page, "bh-minimap-btn")
            self.assertTrue(
                harness.is_visible_within(minimap_btn, timeout_ms=1000),
                "M5 circular minimap trigger [data-testid='bh-minimap-btn'] must be visible",
            )
            minimap_btn.click()

            modal = harness.seam(page, "bh-minimap-modal")
            self.assertTrue(
                harness.is_visible_within(modal, timeout_ms=1500),
                "clicking bh-minimap-btn must open [data-testid='bh-minimap-modal']",
            )
            minimap_canvas = harness.seam(page, "bh-minimap-canvas")
            self.assertTrue(
                harness.is_visible_within(minimap_canvas, timeout_ms=1500),
                "minimap modal must contain visible [data-testid='bh-minimap-canvas']",
            )
            map_img = harness.capture_canvas_image(page, selector='[data-testid="bh-minimap-canvas"]')
            self.assertGreaterEqual(
                harness.count_unique_rgba(map_img),
                6,
                "circular fog-of-war minimap canvas must render visible terrain/fog data",
            )
            session.assert_clean_runtime(self)

    def test_t1_ui_craft_01_crafting_drawer_and_inventory_contract(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            self.assertTrue(
                harness.is_attached_within(harness.seam(page, "bh-craft-drawer"), timeout_ms=1000),
                "M5 crafting drawer seam [data-testid='bh-craft-drawer'] must be present in DOM",
            )
            inv = harness.seam(page, "bh-inventory")
            self.assertTrue(
                harness.is_visible_within(inv, timeout_ms=1000),
                "M5 inventory seam [data-testid='bh-inventory'] must be visible",
            )
            slot_count = inv.locator("button").count()
            self.assertGreaterEqual(
                slot_count,
                1,
                "starter inventory under [data-testid='bh-inventory'] must expose at least 1 item slot",
            )
            session.assert_clean_runtime(self)

    def test_t1_ui_chest_trade_01_chest_and_trade_modal_seams(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            for tid, label in (
                ("bh-chest-modal", "M5 Chest storage modal"),
                ("bh-trade-modal", "M5 Trade Portal modal"),
            ):
                modal = harness.seam(page, tid)
                self.assertTrue(
                    harness.is_attached_within(modal, timeout_ms=1000),
                    f"{label} seam [data-testid='{tid}'] must be attached in DOM",
                )
                semantics = modal.evaluate(
                    "(el) => ({ tag: el.tagName.toLowerCase(), role: (el.getAttribute('role') || '').toLowerCase() })"
                )
                self.assertTrue(
                    semantics["tag"] == "dialog" or semantics["role"] == "dialog",
                    f"{tid} must carry dialog semantics (<dialog> or role='dialog'), got {semantics}",
                )
                self.assertFalse(
                    modal.is_visible(),
                    f"{tid} must be hidden at initial rest so it does not obstruct the game canvas",
                )
                modal_text = modal.evaluate("(el) => el.textContent || ''")
                violations = _find_forbidden_v17_terms(tid, modal_text)
                self.assertEqual(
                    violations,
                    [],
                    f"{tid} contains forbidden v1.7.x / IAP copy: {violations}",
                )
            session.assert_clean_runtime(self)

    def test_t1_ui_rules_01_custom_rules_modal_and_reset_confirm_guard(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            rules_btn = harness.seam(page, "bh-custom-rules-btn")
            self.assertTrue(
                harness.is_visible_within(rules_btn, timeout_ms=1000),
                "M5 Custom Rules trigger [data-testid='bh-custom-rules-btn'] must be visible",
            )
            rules_btn.click()
            rules_modal = harness.seam(page, "bh-custom-rules-modal")
            self.assertTrue(
                harness.is_visible_within(rules_modal, timeout_ms=1500),
                "clicking bh-custom-rules-btn must open [data-testid='bh-custom-rules-modal']",
            )
            page.keyboard.press("Escape")
            harness.wait_frames(page, 2)

            new_world_btn = harness.seam(page, "bh-new-world-btn")
            self.assertTrue(
                harness.is_visible_within(new_world_btn, timeout_ms=1000),
                "M5 New World seam [data-testid='bh-new-world-btn'] must be visible",
            )
            new_world_btn.click()
            self.assertTrue(
                harness.is_visible_within(harness.seam(page, "bh-confirm-reset-btn"), timeout_ms=1500),
                "clicking bh-new-world-btn must reveal confirmation seam [data-testid='bh-confirm-reset-btn']",
            )

    def test_t1_hub_02_hub_card_v16_copy_update(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            page = harness.goto_page(session, f"{_BASE_URL}/", timeout_ms=_boot_timeout_ms())
            card = page.locator('a.game-card[href="/blockheads"]').first
            self.assertTrue(harness.is_visible_within(card, 3000))
            card_text = (card.text_content() or "").strip()
            matched = [marker for marker in V16_HUB_COPY_MARKERS if marker in card_text.lower()]
            self.assertTrue(
                matched,
                f"Hub Blockheads card copy has not been updated for v1.6.x features: {card_text!r}",
            )

    def test_t1_api_02_v16_score_bounds_custom_rules_lock_and_submit_seam(self) -> None:
        custom_payload = harness.make_score_payload(
            nickname="T1CustomLock",
            days_survived=5,
            blocks_mined=50,
            ores_smelted=4,
            items_crafted=5,
            deepest_depth=20,
            mobs_defeated=1,
            bench_tier=2,
            custom_rules_enabled=True,
        )
        custom_resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            custom_payload,
            headers=harness.synthetic_ip_headers("t1_api_02_custom"),
        )
        self.assertEqual(
            custom_resp.status,
            400,
            f"v1.6.x Custom Rules runs must be rejected as unranked (400), got {custom_resp.status}",
        )

        extended_payload = harness.make_score_payload(
            nickname="T1V16Ext",
            days_survived=15,
            blocks_mined=300,
            ores_smelted=20,
            items_crafted=30,
            deepest_depth=180,
            mobs_defeated=8,
            bench_tier=8,
            custom_rules_enabled=False,
        )
        ext_resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            extended_payload,
            headers=harness.synthetic_ip_headers("t1_api_02_ext"),
        )
        self.assertEqual(
            ext_resp.status,
            201,
            f"v1.6.x extended bounds (depth=180, benchTier=8) must be accepted (201), got {ext_resp.status}",
        )

        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            self.assertTrue(
                harness.is_visible_within(harness.seam(session.page, "bh-score-submit"), timeout_ms=1000),
                "M5 score submit seam [data-testid='bh-score-submit'] must be visible",
            )


if __name__ == "__main__":
    unittest.main()
