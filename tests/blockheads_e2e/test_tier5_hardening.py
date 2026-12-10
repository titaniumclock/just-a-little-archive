"""Tier 5: Adversarial hardening regression E2E tests for Blockheads Classic (v1.6.x)."""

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


class Tier5HardeningTests(unittest.TestCase):
    """Permanent Tier 5 Playwright regression tests covering B1-B6 and R2-B1/R2-B2."""

    def test_t5_b1_keyboard_space_blur_and_chest_modal_pause(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=5101, timeout_ms=_boot_timeout_ms())
            page = session.page

            # 1. Space on focused button activates button natively without jumping
            minimap_btn = harness.seam(page, "bh-minimap-btn")
            minimap_modal = harness.seam(page, "bh-minimap-modal")
            minimap_btn.focus()
            page.keyboard.press("Space")
            self.assertTrue(
                harness.is_visible_within(minimap_modal, timeout_ms=1500),
                "Space on focused bh-minimap-btn must open bh-minimap-modal",
            )
            page.keyboard.press("Escape")
            page.wait_for_timeout(120)
            self.assertFalse(minimap_modal.is_visible())

            # 2. Window blur clears held movement keys so Blockhead stops moving
            canvas = harness.seam(page, "bh-canvas", "#bhCanvas")
            cbox = canvas.bounding_box()
            self.assertIsNotNone(cbox)
            assert cbox is not None
            page.mouse.click(cbox["x"] + cbox["width"] * 0.5, cbox["y"] + cbox["height"] * 0.85)
            page.keyboard.press("Escape")
            page.wait_for_timeout(100)

            page.keyboard.down("KeyD")
            page.wait_for_timeout(250)
            page.evaluate("() => window.dispatchEvent(new Event('blur'))")
            page.wait_for_timeout(350)
            img1 = harness.capture_canvas_image(page)
            page.wait_for_timeout(450)
            img2 = harness.capture_canvas_image(page)
            page.keyboard.up("KeyD")

            blur_diff = harness.compute_mean_abs_pixel_diff(img1, img2)
            self.assertLess(
                blur_diff,
                2.5,
                f"held KeyD must stop after window blur (post-blur pixel diff={blur_diff:.3f})",
            )

            # 3. Holding KeyD while bh-chest-modal is open must pause movement and keep modal open
            # Trigger autosave via visibilitychange/pagehide or wait for save, then position BH0 at a natural chest
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            mutated = page.evaluate(
                """async () => {
                  const db = await new Promise((res, rej) => {
                    const req = indexedDB.open('blockheads_classic_db', 1);
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  const rec = await new Promise((res, rej) => {
                    const tx = db.transaction('worlds', 'readonly');
                    const req = tx.objectStore('worlds').get('seed:5101');
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  if (!rec || !rec.saveJson) return false;
                  const data = JSON.parse(rec.saveJson);
                  if (!Array.isArray(data.chests) || data.chests.length === 0) return false;
                  const chest = data.chests[0];
                  const cx = chest.pos.x;
                  const cy = chest.pos.y;
                  data.blockheads[0].x = cx + 0.5;
                  data.blockheads[0].y = cy + 1.0;
                  data.blockheads[0].vx = 0;
                  data.blockheads[0].vy = 0;
                  data.blockheads[0].action_queue = [];
                  data.blockheads[0].active_station = { kind: 'chest', pos: { x: cx, y: cy } };
                  data.camera_x = cx + 0.5;
                  data.camera_y = cy - 0.5;
                  await new Promise((res, rej) => {
                    const tx = db.transaction('worlds', 'readwrite');
                    tx.objectStore('worlds').put({
                      key: 'seed:5101',
                      saveJson: JSON.stringify(data),
                      updatedAt: Date.now(),
                    });
                    tx.oncomplete = () => res(true);
                    tx.onerror = () => rej(tx.error);
                  });
                  db.close();
                  return true;
                }"""
            )
            self.assertTrue(mutated, "must prepare valid save with open chest station")

            harness.reload_blockheads(session, timeout_ms=_boot_timeout_ms())
            page = session.page
            chest_modal = harness.seam(page, "bh-chest-modal")
            self.assertTrue(
                harness.is_visible_within(chest_modal, timeout_ms=2500),
                "bh-chest-modal must open from saved active chest station",
            )
            page.keyboard.down("KeyD")
            page.wait_for_timeout(1100)
            page.keyboard.up("KeyD")
            self.assertTrue(
                chest_modal.is_visible(),
                "holding KeyD while bh-chest-modal is open must not walk away or close the modal",
            )
            session.assert_clean_runtime(self)

    def test_t5_b2_modal_mutual_exclusion_focus_backdrop_and_escape_preserves_queue(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=5201, timeout_ms=_boot_timeout_ms())
            page = session.page

            minimap_btn = harness.seam(page, "bh-minimap-btn")
            minimap_modal = harness.seam(page, "bh-minimap-modal")
            rules_modal = harness.seam(page, "bh-custom-rules-modal")
            reset_modal = page.locator("#bhResetModal")

            # 1. Opening minimap via keyboard moves focus INSIDE the dialog
            minimap_btn.focus()
            page.keyboard.press("Enter")
            self.assertTrue(harness.is_visible_within(minimap_modal, timeout_ms=1500))
            focus_in_modal = page.evaluate(
                "() => Boolean(document.getElementById('bhMinimapModal')?.contains(document.activeElement))"
            )
            self.assertTrue(focus_in_modal, "opening minimap modal must move focus inside the dialog")

            # 2. Clicking backdrop dismisses modal and restores focus to opener
            mbox = minimap_modal.bounding_box()
            self.assertIsNotNone(mbox)
            assert mbox is not None
            page.mouse.click(mbox["x"] + 8, mbox["y"] + 8)
            page.wait_for_timeout(120)
            self.assertFalse(minimap_modal.is_visible(), "backdrop click must dismiss minimap modal")
            restored_id = page.evaluate("() => document.activeElement?.id || ''")
            self.assertEqual(
                restored_id,
                "bhMinimapBtn",
                "closing minimap modal must restore focus to bhMinimapBtn",
            )

            # 3. Opening multiple modals sequentially enforces single-modal mutual exclusion
            minimap_btn.click()
            self.assertTrue(harness.is_visible_within(minimap_modal, timeout_ms=1500))
            page.evaluate("() => document.getElementById('bhCustomRulesBtn')?.click()")
            page.wait_for_timeout(120)
            visible_after_rules = page.evaluate(
                "() => Array.from(document.querySelectorAll('.bh-modal')).filter(el => !el.classList.contains('hidden')).map(el => el.id)"
            )
            self.assertEqual(visible_after_rules, ["bhCustomRulesModal"])
            self.assertFalse(minimap_modal.is_visible())
            self.assertTrue(rules_modal.is_visible())

            page.evaluate("() => document.getElementById('bhNewWorldBtn')?.click()")
            page.wait_for_timeout(120)
            visible_after_reset = page.evaluate(
                "() => Array.from(document.querySelectorAll('.bh-modal')).filter(el => !el.classList.contains('hidden')).map(el => el.id)"
            )
            self.assertEqual(visible_after_reset, ["bhResetModal"])
            self.assertFalse(rules_modal.is_visible())
            self.assertTrue(reset_modal.is_visible())
            page.keyboard.press("Escape")
            page.wait_for_timeout(120)
            self.assertFalse(reset_modal.is_visible())

            # 4. Escape while bh-craft-drawer is open closes drawer WITHOUT wiping queued actions
            canvas = harness.seam(page, "bh-canvas", "#bhCanvas")
            cbox = canvas.bounding_box()
            self.assertIsNotNone(cbox)
            assert cbox is not None
            page.mouse.click(cbox["x"] + cbox["width"] * 0.5, cbox["y"] + cbox["height"] * 0.5)
            craft_drawer = harness.seam(page, "bh-craft-drawer")
            self.assertTrue(
                harness.is_visible_within(craft_drawer, timeout_ms=2000),
                "center-tapping Spawn Portal must open bh-craft-drawer",
            )

            # Queue a movement/mine action on the canvas while craft drawer is open
            page.mouse.click(cbox["x"] + cbox["width"] * 0.78, cbox["y"] + cbox["height"] * 0.52)
            page.wait_for_timeout(100)
            clear_btn = harness.seam(page, "bh-clear-queue-btn")
            q_before = int(clear_btn.get_attribute("data-queue-count") or "0")
            self.assertGreaterEqual(q_before, 1, "canvas tap must queue at least 1 action")
            self.assertTrue(craft_drawer.is_visible(), "craft drawer should still be open before Escape")

            page.keyboard.press("Escape")
            page.wait_for_timeout(120)
            self.assertFalse(
                craft_drawer.is_visible(),
                "first Escape must close the open craft drawer",
            )
            q_after_close = int(clear_btn.get_attribute("data-queue-count") or "0")
            self.assertGreaterEqual(
                q_after_close,
                1,
                "closing station drawer with Escape must preserve queued actions",
            )

            page.keyboard.press("Escape")
            page.wait_for_timeout(120)
            q_after_clear = int(clear_btn.get_attribute("data-queue-count") or "0")
            self.assertEqual(
                q_after_clear,
                0,
                "second Escape with no modal/station open must clear the action queue",
            )
            session.assert_clean_runtime(self)

    def test_t5_b3_circular_minimap_renders_and_clicks_all_four_world_corners(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=5301, timeout_ms=_boot_timeout_ms())
            page = session.page

            result = page.evaluate(
                """async () => {
                  const mod = await import('/games/blockheads/minimap.js');
                  const worldW = 384;
                  const worldH = 160;
                  const sampleW = 96;
                  const sampleH = 40;
                  const spawnX = 192;
                  const seaLevelY = 70;
                  const spaceY = 18;
                  const bhCount = 2;
                  const portalCount = 1;
                  const gridLen = sampleW * sampleH;
                  const buf = new ArrayBuffer(24 + gridLen + bhCount * 6 + portalCount * 5);
                  const u8 = new Uint8Array(buf);
                  const view = new DataView(buf);
                  u8[0] = 0x42; u8[1] = 0x48; u8[2] = 0x4d; u8[3] = 0x4d;
                  view.setUint8(4, 1);
                  view.setUint8(5, 1);
                  view.setUint16(6, worldW, true);
                  view.setUint16(8, worldH, true);
                  view.setUint16(10, sampleW, true);
                  view.setUint16(12, sampleH, true);
                  view.setUint16(14, seaLevelY, true);
                  view.setUint16(16, spaceY, true);
                  view.setUint16(18, spawnX, true);
                  view.setUint8(20, bhCount);
                  view.setUint8(21, portalCount);
                  u8.fill(0x80 | 4, 24, 24 + gridLen);

                  let off = 24 + gridLen;
                  // Active BH 0 at antipode Sky Island (0, 15) -> yellow #facc15
                  view.setUint16(off, 0, true);
                  view.setUint16(off + 2, 15, true);
                  view.setUint8(off + 4, 0x08);
                  view.setUint8(off + 5, 100);
                  off += 6;
                  // Dying BH 1 at antipode deep cave (0, 145) -> red #ef4444
                  view.setUint16(off, 0, true);
                  view.setUint16(off + 2, 145, true);
                  view.setUint8(off + 4, 0x21);
                  view.setUint8(off + 5, 10);
                  off += 6;
                  // Secondary Portal at (0, 20) -> cyan #38bdf8
                  view.setUint16(off, 0, true);
                  view.setUint16(off + 2, 20, true);
                  view.setUint8(off + 4, 1);

                  const parsed = mod.parseMinimapBytes(u8);
                  const canvas = document.createElement('canvas');
                  canvas.width = 280;
                  canvas.height = 280;
                  canvas.style.width = '280px';
                  canvas.style.height = '280px';
                  canvas.style.position = 'fixed';
                  canvas.style.left = '0';
                  canvas.style.top = '0';
                  document.body.appendChild(canvas);

                  mod.renderCircularMinimap(canvas, parsed, 0, 15);
                  const img = canvas.getContext('2d').getImageData(0, 0, 280, 280).data;
                  let yellowPx = 0;
                  let redPx = 0;
                  let cyanPx = 0;
                  for (let i = 0; i < img.length; i += 4) {
                    const r = img[i], g = img[i + 1], b = img[i + 2];
                    if (r > 230 && g > 185 && b < 60) yellowPx += 1;
                    if (r > 215 && g < 90 && b < 90) redPx += 1;
                    if (r < 90 && g > 170 && b > 220) cyanPx += 1;
                  }

                  const cx = 140;
                  const cy = 140;
                  const radius = 280 * 0.39;
                  const corners = [
                    { tx: 0, ty: 15 },
                    { tx: 383, ty: 15 },
                    { tx: 0, ty: 145 },
                    { tx: 383, ty: 145 },
                  ];
                  const roundTrips = corners.map(({ tx, ty }) => {
                    const norm = mod.tileToGlobeNorm(parsed, tx, ty);
                    const r = Math.hypot(norm.u, norm.v);
                    const hit = mod.minimapPointToTile(canvas, parsed, cx + norm.u * radius, cy + norm.v * radius);
                    const rawDx = Math.abs(hit.tx - tx);
                    const wrappedDx = Math.min(rawDx, worldW - rawDx);
                    const dy = Math.abs(hit.ty - ty);
                    return { tx, ty, r, hit, errDist: Math.hypot(wrappedDx, dy) };
                  });

                  const invalidHits = {
                    nanX: mod.minimapPointToTile(canvas, parsed, NaN, 140),
                    nanY: mod.minimapPointToTile(canvas, parsed, 140, NaN),
                    undefBoth: mod.minimapPointToTile(canvas, parsed, undefined, undefined),
                    infX: mod.minimapPointToTile(canvas, parsed, Infinity, 140),
                    negInfX: mod.minimapPointToTile(canvas, parsed, -Infinity, 140),
                    infY: mod.minimapPointToTile(canvas, parsed, 140, Infinity),
                    negInfY: mod.minimapPointToTile(canvas, parsed, 140, -Infinity),
                    outOfDisc: mod.minimapPointToTile(canvas, parsed, 2, 2),
                    nanTileToNorm: mod.tileToGlobeNorm(parsed, NaN, 15),
                    negInfTileToNorm: mod.tileToGlobeNorm(parsed, 0, -Infinity),
                  };

                  canvas.remove();
                  return { yellowPx, redPx, cyanPx, roundTrips, invalidHits };
                }"""
            )
            self.assertGreater(result["yellowPx"], 0, "antipode Sky Island active BH pin must be visible")
            self.assertGreater(result["redPx"], 0, "antipode deep cave dying BH pin must be visible")
            self.assertGreater(result["cyanPx"], 0, "antipode Sky Island secondary portal pin must be visible")
            for rt in result["roundTrips"]:
                self.assertLessEqual(rt["r"], 0.99, f"corner {rt} must lie inside circular clip")
                self.assertLessEqual(
                    rt["errDist"],
                    2.0,
                    f"corner {rt} must round-trip within <= 2 tiles via minimapPointToTile",
                )
            for label, val in result["invalidHits"].items():
                self.assertIsNone(val, f"invalid minimap probe {label} must return null, got {val!r}")

            # Synthetic click event without clientX/clientY must never jump camera or emit NaN toast
            minimap_btn = harness.seam(page, "bh-minimap-btn")
            minimap_modal = harness.seam(page, "bh-minimap-modal")
            minimap_btn.click()
            self.assertTrue(harness.is_visible_within(minimap_modal, timeout_ms=1500))
            toast_before = (harness.seam(page, "bh-toast", "#bhToast").text_content() or "").strip()
            minimap_before = page.evaluate(
                """() => {
                  const c = document.getElementById('bhMinimapCanvas');
                  const ctx = c?.getContext('2d');
                  if (!c || !ctx) return null;
                  const data = ctx.getImageData(0, 0, c.width, c.height).data;
                  let hash = 2166136261 >>> 0;
                  for (let i = 0; i < data.length; i += 1) {
                    hash ^= data[i];
                    hash = Math.imul(hash, 16777619) >>> 0;
                  }
                  return { len: data.length, hash };
                }"""
            )
            page.evaluate(
                "() => document.getElementById('bhMinimapCanvas')?.dispatchEvent(new Event('click'))"
            )
            page.wait_for_timeout(120)
            toast_after = (harness.seam(page, "bh-toast", "#bhToast").text_content() or "").strip()
            minimap_after = page.evaluate(
                """() => {
                  const c = document.getElementById('bhMinimapCanvas');
                  const ctx = c?.getContext('2d');
                  if (!c || !ctx) return null;
                  const data = ctx.getImageData(0, 0, c.width, c.height).data;
                  let hash = 2166136261 >>> 0;
                  for (let i = 0; i < data.length; i += 1) {
                    hash ^= data[i];
                    hash = Math.imul(hash, 16777619) >>> 0;
                  }
                  return { len: data.length, hash };
                }"""
            )
            self.assertNotIn(
                "NaN",
                toast_after,
                f"synthetic minimap click without coordinates must not produce NaN toast: {toast_after!r}",
            )
            self.assertEqual(
                toast_after,
                toast_before,
                f"synthetic minimap click without coordinates must not alter toast (before={toast_before!r}, after={toast_after!r})",
            )
            self.assertIsNotNone(minimap_before)
            self.assertEqual(
                minimap_after,
                minimap_before,
                "synthetic minimap click without coordinates must leave camera viewport marker unchanged",
            )
            page.keyboard.press("Escape")
            page.wait_for_timeout(120)
            session.assert_clean_runtime(self)

    def test_t5_b4_korean_localized_leaderboard_and_hub_ticker_detail(self) -> None:
        nick = "한글표기검증"
        resp = harness.http_post_json(
            _BASE_URL,
            "/api/arcade/blockheads/scores",
            {
                "nickname": nick,
                "daysSurvived": 8,
                "blocksMined": 95,
                "oresSmelted": 6,
                "itemsCrafted": 10,
                "deepestDepth": 28,
                "mobsDefeated": 2,
                "benchTier": 3,
                "customRulesEnabled": False,
            },
            headers={"X-Forwarded-For": "198.51.100.204"},
        )
        self.assertEqual(resp.status, 201)

        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=5401, timeout_ms=_boot_timeout_ms())
            page = session.page
            page.locator("#bhRefreshBtn").click()
            page.wait_for_timeout(350)
            board_text = page.locator("#bhBoardBody").inner_text()
            self.assertIn(nick, board_text)
            self.assertIn("8일 생존 · 채굴 95 · 제련 6 · 최대깊이 28m", board_text)
            self.assertNotIn("Day 8", board_text)
            self.assertNotIn("Mined 95", board_text)
            session.assert_clean_runtime(self)

        with _browser().open_page(viewport=(1280, 720)) as session:
            page = harness.goto_page(session, f"{_BASE_URL}/", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(500)
            ticker_text = page.locator("#hubTickerList").inner_text()
            self.assertIn(nick, ticker_text)
            self.assertIn("8일 생존 · 채굴 95 · 제련 6 · 최대깊이 28m", ticker_text)
            self.assertNotIn("Day 8", ticker_text)
            self.assertNotIn("Mined 95", ticker_text)
            session.assert_clean_runtime(self)

    def test_t5_b5_corrupt_legacy_v2_save_archived_without_false_toast(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            session.add_init_script(
                """(() => {
                  if (!sessionStorage.getItem('t5_b5_seeded')) {
                    sessionStorage.setItem('t5_b5_seeded', '1');
                    localStorage.setItem(
                      'blockheads_classic_save_v1',
                      JSON.stringify({ version: 2, corrupt: true, seed: 777 }),
                    );
                  }
                })();"""
            )
            harness.boot_blockheads(session, _BASE_URL, seed=None, timeout_ms=_boot_timeout_ms())
            page = session.page
            page.wait_for_timeout(300)

            toast_text = (harness.seam(page, "bh-toast", "#bhToast").text_content() or "").strip()
            self.assertNotIn(
                "안전하게 이전했습니다",
                toast_text,
                f"corrupt legacy v2 save must never emit false migration success toast: {toast_text}",
            )
            self.assertIn(
                "백업 보관함",
                toast_text,
                f"corrupt legacy v2 save must emit honest backup notice: {toast_text}",
            )

            storage_state = page.evaluate(
                """async () => {
                  const legacyRemaining = localStorage.getItem('blockheads_classic_save_v1');
                  const db = await new Promise((res, rej) => {
                    const req = indexedDB.open('blockheads_classic_db', 1);
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  const backups = await new Promise((res, rej) => {
                    const tx = db.transaction('legacy_backups', 'readonly');
                    const req = tx.objectStore('legacy_backups').getAll();
                    req.onsuccess = () => res(req.result || []);
                    req.onerror = () => rej(req.error);
                  });
                  db.close();
                  return { legacyRemaining, backups };
                }"""
            )
            self.assertIsNone(
                storage_state["legacyRemaining"],
                "corrupt legacy localStorage key should be cleared after archiving to legacy_backups",
            )
            self.assertGreaterEqual(
                len(storage_state["backups"]),
                1,
                "corrupt legacy v2 save must be preserved in IndexedDB legacy_backups",
            )
            self.assertTrue(
                any('"corrupt":true' in str(rec.get("raw", "")) for rec in storage_state["backups"]),
                "backup record must retain the raw corrupt legacy payload",
            )
            session.assert_clean_runtime(self)

    def test_t5_b6_hostile_audio_context_never_aborts_ui_clicks(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            session.add_init_script(
                """(() => {
                  class HostileAudioContext {
                    constructor() {
                      this.state = 'suspended';
                      this.sampleRate = 48000;
                      this.currentTime = 0;
                      this.destination = {};
                    }
                    resume() {
                      return undefined;
                    }
                    createBuffer() {
                      throw new DOMException('unsupported', 'NotSupportedError');
                    }
                    createOscillator() {
                      throw new DOMException('blocked', 'InvalidStateError');
                    }
                  }
                  window.AudioContext = HostileAudioContext;
                  window.webkitAudioContext = HostileAudioContext;
                })();"""
            )
            harness.boot_blockheads(session, _BASE_URL, seed=5601, timeout_ms=_boot_timeout_ms())
            page = session.page
            self.assertTrue(
                page.evaluate(
                    "() => Boolean(window.AudioContext && window.AudioContext.name === 'HostileAudioContext')"
                ),
                "HostileAudioContext stub must remain installed on the booted page",
            )

            minimap_btn = harness.seam(page, "bh-minimap-btn")
            minimap_modal = harness.seam(page, "bh-minimap-modal")
            minimap_btn.click()
            self.assertTrue(
                harness.is_visible_within(minimap_modal, timeout_ms=1500),
                "hostile AudioContext must not prevent bh-minimap-btn from opening the minimap",
            )
            page.keyboard.press("Escape")
            page.wait_for_timeout(120)

            meditate_btn = harness.seam(page, "bh-meditate-btn")
            meditate_btn.click()
            page.wait_for_timeout(150)
            self.assertEqual(meditate_btn.get_attribute("data-active"), "true")

            session.assert_clean_runtime(self)

    def test_t5_r2_b1_init_scripts_replay_across_crash_recovery(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            session.add_init_script("(() => { window.__t5R2B1Marker = 'replayed_ok'; })();")
            old_page = session.page
            _browser()._replace_after_crash(session)
            self.assertIsNot(
                session.page,
                old_page,
                "_replace_after_crash must replace session.page with a fresh Page instance",
            )
            self.assertTrue(old_page.is_closed(), "pre-crash page must be closed after recovery")

            harness.boot_blockheads(session, _BASE_URL, seed=5701, timeout_ms=_boot_timeout_ms())
            page = session.page
            marker = page.evaluate("() => window.__t5R2B1Marker || ''")
            self.assertEqual(
                marker,
                "replayed_ok",
                "recorded PageSession init scripts must replay cleanly after _replace_after_crash",
            )
            session.assert_clean_runtime(self)

    def test_t5_r6_jetpack_landing_and_rejected_sleep_meditate_toasts(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=6101, timeout_ms=_boot_timeout_ms())
            page = session.page

            # Force save into IndexedDB, unload /blockheads to same-origin /api/health so
            # pagehide/autosave cannot race-overwrite the seeded save, then equip Jetpack.
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)
            seeded_surface = page.evaluate(
                """async () => {
                  const db = await new Promise((res, rej) => {
                    const req = indexedDB.open('blockheads_classic_db', 1);
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  const rec = await new Promise((res, rej) => {
                    const tx = db.transaction('worlds', 'readonly');
                    const req = tx.objectStore('worlds').get('seed:6101');
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  if (!rec || !rec.saveJson) {
                    db.close();
                    return false;
                  }
                  const data = JSON.parse(rec.saveJson);
                  data.blockheads[0].equipment.torso = { item: 'jetpack', qty: 1, durability: 120 };
                  data.blockheads[0].jetpack_fuel = 10.0;
                  data.blockheads[0].stats.energy = 50.0;
                  data.blockheads[0].activity = { kind: 'idle' };
                  data.blockheads[0].action_queue = [];
                  await new Promise((res, rej) => {
                    const tx = db.transaction('worlds', 'readwrite');
                    tx.objectStore('worlds').put({
                      key: 'seed:6101',
                      saveJson: JSON.stringify(data),
                      updatedAt: Date.now(),
                    });
                    tx.oncomplete = () => res(true);
                    tx.onerror = () => rej(tx.error);
                  });
                  db.close();
                  return true;
                }"""
            )
            self.assertTrue(seeded_surface, "must seed surface Jetpack save in IndexedDB")

            harness.boot_blockheads(session, _BASE_URL, seed=6101, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")

            # (a) Surface Jetpack takeoff -> flying toast -> landing -> honest landing toast (NEVER out-of-fuel).
            fly_btn = page.locator("#bhVehicleRow button", has_text="제트팩 비행")
            self.assertTrue(
                harness.is_visible_within(fly_btn, timeout_ms=2000),
                "equipped Jetpack must show '제트팩 비행' button",
            )
            fly_btn.click()
            page.wait_for_timeout(180)
            takeoff_toast = (toast.text_content() or "").strip()
            self.assertIn(
                "시작했습니다",
                takeoff_toast,
                f"Jetpack takeoff must emit start toast, got {takeoff_toast!r}",
            )

            land_btn = page.locator("#bhVehicleRow button", has_text="제트팩 착륙")
            self.assertTrue(
                harness.is_visible_within(land_btn, timeout_ms=2000),
                "flying Jetpack must switch button label to '제트팩 착륙'",
            )
            land_btn.click()
            page.wait_for_timeout(180)
            land_toast = (toast.text_content() or "").strip()
            fuel_text = (page.locator("#valFuel").text_content() or "").strip()
            self.assertIn(
                "착륙",
                land_toast,
                f"Jetpack landing must emit landing confirmation toast, got {land_toast!r}",
            )
            self.assertNotIn(
                "연료가 부족",
                land_toast,
                f"Jetpack landing at {fuel_text} fuel must NEVER emit out-of-fuel toast: {land_toast!r}",
            )
            self.assertTrue(
                harness.is_visible_within(
                    page.locator("#bhVehicleRow button", has_text="제트팩 비행"),
                    timeout_ms=2000,
                ),
                "landed Jetpack must restore '제트팩 비행' button",
            )

            # Verify sleep/wake and meditate/stop toggle cleanly on open surface.
            sleep_btn = harness.seam(page, "bh-sleep-btn")
            meditate_btn = harness.seam(page, "bh-meditate-btn")
            sleep_btn.click()
            page.wait_for_timeout(140)
            self.assertEqual(sleep_btn.get_attribute("data-active"), "true")
            self.assertIn("휴식을 시작했습니다", (toast.text_content() or "").strip())
            sleep_btn.click()
            page.wait_for_timeout(140)
            self.assertEqual(sleep_btn.get_attribute("data-active"), "false")
            self.assertIn("일어났습니다", (toast.text_content() or "").strip())

            meditate_btn.click()
            page.wait_for_timeout(140)
            self.assertEqual(meditate_btn.get_attribute("data-active"), "true")
            self.assertIn("명상을 시작했습니다", (toast.text_content() or "").strip())
            meditate_btn.click()
            page.wait_for_timeout(140)
            self.assertEqual(meditate_btn.get_attribute("data-active"), "false")
            self.assertIn("명상을 중단했습니다", (toast.text_content() or "").strip())

            # (b) & (c) Seed a valid v2 save with BH0 embedded inside a completely sealed powered
            # concealed solid-rock elevator shaft with Jetpack + 10.0 fuel.
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)
            sealed_info = page.evaluate(
                """async () => {
                  const decodeRleB64 = (b64, expectedLen) => {
                    const bin = atob(b64);
                    const out = new Uint8Array(expectedLen);
                    let pos = 0;
                    for (let i = 0; i < bin.length; i += 2) {
                      const run = bin.charCodeAt(i);
                      const val = bin.charCodeAt(i + 1);
                      out.fill(val, pos, pos + run);
                      pos += run;
                    }
                    return out;
                  };
                  const encodeRleB64 = (arr) => {
                    const chunks = [];
                    let i = 0;
                    while (i < arr.length) {
                      const val = arr[i];
                      let run = 1;
                      while (i + run < arr.length && arr[i + run] === val && run < 255) {
                        run += 1;
                      }
                      chunks.push(run, val);
                      i += run;
                    }
                    let bin = '';
                    for (let k = 0; k < chunks.length; k += 8192) {
                      bin += String.fromCharCode(...chunks.slice(k, k + 8192));
                    }
                    return btoa(bin);
                  };

                  const db = await new Promise((res, rej) => {
                    const req = indexedDB.open('blockheads_classic_db', 1);
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  const rec = await new Promise((res, rej) => {
                    const tx = db.transaction('worlds', 'readonly');
                    const req = tx.objectStore('worlds').get('seed:6101');
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  if (!rec || !rec.saveJson) {
                    db.close();
                    return null;
                  }
                  const data = JSON.parse(rec.saveJson);
                  const w = data.width;
                  const h = data.height;
                  const n = w * h;
                  const tiles = decodeRleB64(data.tiles_rle_b64, n);
                  const fluid = decodeRleB64(data.fluid_rle_b64, n);
                  const frozen = decodeRleB64(data.frozen_fluid_rle_b64, n);
                  const wires = decodeRleB64(data.wire_flags_rle_b64, n);

                  const wrapX = (x) => ((x % w) + w) % w;
                  const setTile = (x, y, tag) => {
                    const idx = y * w + wrapX(x);
                    tiles[idx] = tag;
                    fluid[idx] = 0;
                    frozen[idx] = 0;
                  };
                  const setWireFlag = (x, y, mask) => {
                    const idx = y * w + wrapX(x);
                    wires[idx] |= mask;
                  };

                  const AIR = 0;
                  const STONE = 14;
                  const SOLAR_PANEL = 92;
                  const ELEVATOR_MOTOR = 101;
                  const WIRE_HAS_WIRE = 0x01;
                  const OVERLAY_ELEVATOR_SHAFT = 0x04;

                  const sx = wrapX(data.spawn_x + 8);
                  const fy = data.origin_surface_y[sx];
                  // Seal columns (sx - 1)..=(sx + 1) solid Stone top-to-bottom.
                  for (let dx = -1; dx <= 1; dx += 1) {
                    for (let y = 1; y < h - 1; y += 1) {
                      setTile(sx + dx, y, STONE);
                      wires[y * w + wrapX(sx + dx)] = 0;
                    }
                  }
                  // Open skylight above SolarPanel at (sx - 2, fy - 1) and wire into ElevatorMotor at (sx, fy - 1).
                  for (let y = 0; y < fy - 1; y += 1) {
                    setTile(sx - 2, y, AIR);
                  }
                  setTile(sx - 2, fy - 1, SOLAR_PANEL);
                  setWireFlag(sx - 2, fy - 1, WIRE_HAS_WIRE);
                  setWireFlag(sx - 1, fy - 1, WIRE_HAS_WIRE);
                  setTile(sx, fy - 1, ELEVATOR_MOTOR);
                  setWireFlag(sx, fy - 1, WIRE_HAS_WIRE | OVERLAY_ELEVATOR_SHAFT);
                  for (let y = fy; y <= fy + 10; y += 1) {
                    setTile(sx, y, STONE);
                    setWireFlag(sx, y, OVERLAY_ELEVATOR_SHAFT);
                  }
                  setTile(sx, fy - 2, STONE);

                  data.tiles_rle_b64 = encodeRleB64(tiles);
                  data.fluid_rle_b64 = encodeRleB64(fluid);
                  data.frozen_fluid_rle_b64 = encodeRleB64(frozen);
                  data.wire_flags_rle_b64 = encodeRleB64(wires);
                  data.time_of_day = 0.5;
                  const startX = sx + 0.5;
                  const startY = fy + 4.0;
                  data.blockheads[0].x = startX;
                  data.blockheads[0].y = startY;
                  data.blockheads[0].vx = 0;
                  data.blockheads[0].vy = 0;
                  data.blockheads[0].activity = { kind: 'riding_elevator' };
                  data.blockheads[0].action_queue = [];
                  data.blockheads[0].equipment.torso = { item: 'jetpack', qty: 1, durability: 120 };
                  data.blockheads[0].jetpack_fuel = 10.0;
                  data.camera_x = startX;
                  data.camera_y = startY - 1.0;

                  await new Promise((res, rej) => {
                    const tx = db.transaction('worlds', 'readwrite');
                    tx.objectStore('worlds').put({
                      key: 'seed:6101',
                      saveJson: JSON.stringify(data),
                      updatedAt: Date.now(),
                    });
                    tx.oncomplete = () => res(true);
                    tx.onerror = () => rej(tx.error);
                  });
                  db.close();
                  return { startX, startY };
                }"""
            )
            self.assertIsNotNone(sealed_info, "must seed sealed concealed elevator save in IndexedDB")
            assert sealed_info is not None

            harness.boot_blockheads(session, _BASE_URL, seed=6101, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")
            sleep_btn = harness.seam(page, "bh-sleep-btn")
            meditate_btn = harness.seam(page, "bh-meditate-btn")

            # (b) Clicking '제트팩 비행' inside sealed concealed solid-rock elevator rejects cleanly
            #     without consuming fuel or teleporting, and reports localized unavailability.
            sealed_fly_btn = page.locator("#bhVehicleRow button", has_text="제트팩 비행")
            self.assertTrue(harness.is_visible_within(sealed_fly_btn, timeout_ms=2000))
            sealed_fly_btn.click()
            page.wait_for_timeout(180)
            sealed_fly_toast = (toast.text_content() or "").strip()
            self.assertNotIn(
                "연료가 부족",
                sealed_fly_toast,
                f"sealed elevator Jetpack rejection at 100% fuel must NOT say out-of-fuel: {sealed_fly_toast!r}",
            )
            self.assertNotIn(
                "시작했습니다",
                sealed_fly_toast,
                f"sealed elevator Jetpack rejection must NOT emit takeoff toast: {sealed_fly_toast!r}",
            )
            self.assertIn(
                "조작할 수 없습니다",
                sealed_fly_toast,
                f"sealed elevator Jetpack rejection must emit localized unavailability toast: {sealed_fly_toast!r}",
            )

            # (c) Clicking bh-sleep-btn and bh-meditate-btn inside sealed concealed elevator keeps
            #     data-active='false' and emits honest Korean rejection toasts.
            sleep_btn.click()
            page.wait_for_timeout(160)
            sleep_reject_toast = (toast.text_content() or "").strip()
            self.assertEqual(sleep_btn.get_attribute("data-active"), "false")
            self.assertIn(
                "시작할 수 없습니다",
                sleep_reject_toast,
                f"rejected sleep must emit honest rejection toast: {sleep_reject_toast!r}",
            )
            self.assertNotIn("시작했습니다", sleep_reject_toast)

            meditate_btn.click()
            page.wait_for_timeout(160)
            med_reject_toast = (toast.text_content() or "").strip()
            self.assertEqual(meditate_btn.get_attribute("data-active"), "false")
            self.assertIn(
                "시작할 수 없습니다",
                med_reject_toast,
                f"rejected meditate must emit honest rejection toast: {med_reject_toast!r}",
            )
            self.assertNotIn("시작했습니다", med_reject_toast)

            # Verify BH0 did NOT teleport, stayed RidingElevator, and consumed zero fuel.
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            post_bh = page.evaluate(
                """async () => {
                  const db = await new Promise((res, rej) => {
                    const req = indexedDB.open('blockheads_classic_db', 1);
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  const rec = await new Promise((res, rej) => {
                    const tx = db.transaction('worlds', 'readonly');
                    const req = tx.objectStore('worlds').get('seed:6101');
                    req.onsuccess = () => res(req.result);
                    req.onerror = () => rej(req.error);
                  });
                  db.close();
                  if (!rec || !rec.saveJson) return null;
                  const bh = JSON.parse(rec.saveJson).blockheads[0];
                  return {
                    x: bh.x,
                    y: bh.y,
                    activity: bh.activity?.kind,
                    fuel: bh.jetpack_fuel,
                  };
                }"""
            )
            self.assertIsNotNone(post_bh)
            assert post_bh is not None
            self.assertEqual(post_bh["activity"], "riding_elevator")
            self.assertAlmostEqual(post_bh["x"], sealed_info["startX"], delta=1e-3)
            self.assertAlmostEqual(post_bh["y"], sealed_info["startY"], delta=1e-3)
            self.assertAlmostEqual(post_bh["fuel"], 10.0, delta=1e-3)

            session.assert_clean_runtime(self)

    def test_t5_r7_vehicle_reboard_and_steam_locomotive_refuel_and_drive(self) -> None:
        seed_helpers_js = """
          const decodeRleB64 = (b64, expectedLen) => {
            const bin = atob(b64);
            const out = new Uint8Array(expectedLen);
            let pos = 0;
            for (let i = 0; i < bin.length; i += 2) {
              const run = bin.charCodeAt(i);
              const val = bin.charCodeAt(i + 1);
              out.fill(val, pos, pos + run);
              pos += run;
            }
            return out;
          };
          const encodeRleB64 = (arr) => {
            const chunks = [];
            let i = 0;
            while (i < arr.length) {
              const val = arr[i];
              let run = 1;
              while (i + run < arr.length && arr[i + run] === val && run < 255) {
                run += 1;
              }
              chunks.push(run, val);
              i += run;
            }
            let bin = '';
            for (let k = 0; k < chunks.length; k += 8192) {
              bin += String.fromCharCode(...chunks.slice(k, k + 8192));
            }
            return btoa(bin);
          };
          const openDb = () => new Promise((res, rej) => {
            const req = indexedDB.open('blockheads_classic_db', 1);
            req.onsuccess = () => res(req.result);
            req.onerror = () => rej(req.error);
          });
          const readSlot = async (db, key) => new Promise((res, rej) => {
            const tx = db.transaction('worlds', 'readonly');
            const req = tx.objectStore('worlds').get(key);
            req.onsuccess = () => res(req.result);
            req.onerror = () => rej(req.error);
          });
          const writeSlot = async (db, key, data) => new Promise((res, rej) => {
            const tx = db.transaction('worlds', 'readwrite');
            tx.objectStore('worlds').put({ key, saveJson: JSON.stringify(data), updatedAt: Date.now() });
            tx.oncomplete = () => res(true);
            tx.onerror = () => rej(tx.error);
          });
        """

        # (a) Handcar deploy -> drive -> exit ('하차') -> #bhGearStrip stays visible with
        #     '핸드카 탑승' -> click -> re-boards cleanly ('탈것에 탑승했습니다.', '핸드카 하차').
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=7101, timeout_ms=_boot_timeout_ms())
            page = session.page
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)

            seeded_handcar = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:7101');
                  if (!rec || !rec.saveJson) {{ db.close(); return null; }}
                  const data = JSON.parse(rec.saveJson);
                  const w = data.width, h = data.height, n = w * h;
                  const tiles = decodeRleB64(data.tiles_rle_b64, n);
                  const fluid = decodeRleB64(data.fluid_rle_b64, n);
                  const frozen = decodeRleB64(data.frozen_fluid_rle_b64, n);
                  const wrapX = (x) => ((x % w) + w) % w;
                  const setTile = (x, y, tag, liq = 0) => {{
                    const idx = y * w + wrapX(x);
                    tiles[idx] = tag;
                    fluid[idx] = liq;
                    frozen[idx] = 0;
                  }};
                  const sx = wrapX(data.spawn_x + 4);
                  const fy = data.origin_surface_y[sx];
                  for (let dx = -2; dx <= 14; dx += 1) {{
                    for (let y = fy - 4; y <= fy - 1; y += 1) setTile(sx + dx, y, 0, 0);
                    setTile(sx + dx, fy, 14, 0);
                    setTile(sx + dx, fy - 1, 96, 0);
                  }}
                  data.tiles_rle_b64 = encodeRleB64(tiles);
                  data.fluid_rle_b64 = encodeRleB64(fluid);
                  data.frozen_fluid_rle_b64 = encodeRleB64(frozen);
                  data.vehicles = [];
                  data.creatures = [];
                  const bh = data.blockheads[0];
                  bh.x = sx + 0.5;
                  bh.y = fy;
                  bh.vx = 0; bh.vy = 0;
                  bh.activity = {{ kind: 'idle' }};
                  bh.action_queue = [];
                  bh.equipment = {{ head: null, torso: null, legs: null, feet: null }};
                  bh.inventory.slots = new Array(8).fill(null);
                  bh.inventory.slots[0] = {{ item: 'handcar', qty: 1, durability: null }};
                  bh.selected_slot = 0;
                  data.camera_x = bh.x;
                  data.camera_y = bh.y - 1.0;
                  await writeSlot(db, 'seed:7101', data);
                  db.close();
                  return {{ startX: bh.x, fy }};
                }}"""
            )
            self.assertIsNotNone(seeded_handcar)
            harness.boot_blockheads(session, _BASE_URL, seed=7101, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")
            gear_strip = page.locator("#bhGearStrip")

            deploy_btn = page.locator("#bhVehicleRow button", has_text="보트·열차 탑승/배치")
            self.assertTrue(harness.is_visible_within(deploy_btn, timeout_ms=2000))
            deploy_btn.click()
            page.wait_for_timeout(160)
            self.assertIn("탑승했습니다", (toast.text_content() or "").strip())

            # Drive right cleanly with KeyD
            page.evaluate("() => document.activeElement?.blur()")
            page.keyboard.down("KeyD")
            page.wait_for_timeout(350)
            page.keyboard.up("KeyD")
            page.wait_for_timeout(120)

            exit_hc_btn = page.locator("#bhVehicleRow button", has_text="핸드카 하차")
            self.assertTrue(harness.is_visible_within(exit_hc_btn, timeout_ms=2000))
            exit_hc_btn.click()
            page.wait_for_timeout(180)
            self.assertIn("하차했습니다", (toast.text_content() or "").strip())
            self.assertTrue(
                gear_strip.is_visible(),
                "#bhGearStrip must stay visible after dismounting parked Handcar",
            )
            reboard_hc_btn = page.locator("#bhVehicleRow button", has_text="핸드카 탑승")
            self.assertTrue(
                harness.is_visible_within(reboard_hc_btn, timeout_ms=2000),
                "parked Handcar must render '핸드카 탑승' re-board button",
            )
            reboard_hc_btn.click()
            page.wait_for_timeout(180)
            self.assertIn("탑승했습니다", (toast.text_content() or "").strip())
            self.assertTrue(
                harness.is_visible_within(
                    page.locator("#bhVehicleRow button", has_text="핸드카 하차"),
                    timeout_ms=2000,
                ),
                "re-boarding Handcar must restore '핸드카 하차' button",
            )
            session.assert_clean_runtime(self)

        # (b) Wooden Boat deploy -> exit with ZERO other gear -> #bhGearStrip stays visible
        #     with '나무 보트 탑승' -> click -> re-boards cleanly.
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=7102, timeout_ms=_boot_timeout_ms())
            page = session.page
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)
            seeded_boat = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:7102');
                  if (!rec || !rec.saveJson) {{ db.close(); return false; }}
                  const data = JSON.parse(rec.saveJson);
                  const w = data.width, h = data.height, n = w * h;
                  const tiles = decodeRleB64(data.tiles_rle_b64, n);
                  const fluid = decodeRleB64(data.fluid_rle_b64, n);
                  const frozen = decodeRleB64(data.frozen_fluid_rle_b64, n);
                  const wrapX = (x) => ((x % w) + w) % w;
                  const setTile = (x, y, tag, liq = 0) => {{
                    const idx = y * w + wrapX(x);
                    tiles[idx] = tag;
                    fluid[idx] = liq;
                    frozen[idx] = 0;
                  }};
                  const sx = wrapX(data.spawn_x + 4);
                  const fy = data.origin_surface_y[sx];
                  // Carve an open 8-wide 2-deep water basin bounded by Stone walls/floor.
                  for (let dx = -3; dx <= 5; dx += 1) {{
                    for (let y = fy - 4; y <= fy - 1; y += 1) setTile(sx + dx, y, 0, 0);
                    setTile(sx + dx, fy + 2, 14, 0);
                  }}
                  setTile(sx - 3, fy, 14, 0);
                  setTile(sx - 3, fy + 1, 14, 0);
                  setTile(sx + 5, fy, 14, 0);
                  setTile(sx + 5, fy + 1, 14, 0);
                  for (let dx = -2; dx <= 4; dx += 1) {{
                    setTile(sx + dx, fy, 1, 8);
                    setTile(sx + dx, fy + 1, 1, 8);
                  }}
                  data.tiles_rle_b64 = encodeRleB64(tiles);
                  data.fluid_rle_b64 = encodeRleB64(fluid);
                  data.frozen_fluid_rle_b64 = encodeRleB64(frozen);
                  data.vehicles = [];
                  data.creatures = [];
                  const bh = data.blockheads[0];
                  bh.x = sx + 0.5;
                  bh.y = fy + 0.85;
                  bh.vx = 0; bh.vy = 0;
                  bh.activity = {{ kind: 'swimming' }};
                  bh.action_queue = [];
                  bh.equipment = {{ head: null, torso: null, legs: null, feet: null }};
                  bh.inventory.slots = new Array(8).fill(null);
                  bh.inventory.slots[0] = {{ item: 'wooden_boat', qty: 1, durability: null }};
                  bh.selected_slot = 0;
                  data.camera_x = bh.x;
                  data.camera_y = bh.y - 1.0;
                  await writeSlot(db, 'seed:7102', data);
                  db.close();
                  return true;
                }}"""
            )
            self.assertTrue(seeded_boat)
            harness.boot_blockheads(session, _BASE_URL, seed=7102, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")
            gear_strip = page.locator("#bhGearStrip")

            boat_deploy = page.locator("#bhVehicleRow button", has_text="보트·열차 탑승/배치")
            self.assertTrue(harness.is_visible_within(boat_deploy, timeout_ms=2000))
            boat_deploy.click()
            page.wait_for_timeout(160)
            self.assertIn("탑승했습니다", (toast.text_content() or "").strip())

            boat_exit = page.locator("#bhVehicleRow button", has_text="나무 보트 하차")
            self.assertTrue(harness.is_visible_within(boat_exit, timeout_ms=2000))
            boat_exit.click()
            page.wait_for_timeout(180)
            self.assertIn("하차했습니다", (toast.text_content() or "").strip())
            self.assertTrue(
                gear_strip.is_visible(),
                "#bhGearStrip must remain visible after exiting Wooden Boat with zero other gear",
            )
            boat_reboard = page.locator("#bhVehicleRow button", has_text="나무 보트 탑승")
            self.assertTrue(
                harness.is_visible_within(boat_reboard, timeout_ms=2000),
                "parked Wooden Boat must render '나무 보트 탑승' button",
            )
            boat_reboard.click()
            page.wait_for_timeout(180)
            self.assertIn("탑승했습니다", (toast.text_content() or "").strip())
            self.assertTrue(
                harness.is_visible_within(
                    page.locator("#bhVehicleRow button", has_text="나무 보트 하차"),
                    timeout_ms=2000,
                ),
                "re-boarding Wooden Boat must restore '나무 보트 하차' button",
            )
            session.assert_clean_runtime(self)

        # (c) Steam Locomotive deploy on flat Steel Rails with Coal & PassengerCar/FreightCar ->
        #     verify locomotive fuel display + refuel button + couple buttons + WCAG 2.1 contrast +
        #     touch targets + refuel -> fuel increases -> couple cars -> KeyD drives forward > 0.5 tiles.
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=7103, timeout_ms=_boot_timeout_ms())
            page = session.page
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)
            seeded_loco = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:7103');
                  if (!rec || !rec.saveJson) {{ db.close(); return null; }}
                  const data = JSON.parse(rec.saveJson);
                  const w = data.width, h = data.height, n = w * h;
                  const tiles = decodeRleB64(data.tiles_rle_b64, n);
                  const fluid = decodeRleB64(data.fluid_rle_b64, n);
                  const frozen = decodeRleB64(data.frozen_fluid_rle_b64, n);
                  const wrapX = (x) => ((x % w) + w) % w;
                  const setTile = (x, y, tag, liq = 0) => {{
                    const idx = y * w + wrapX(x);
                    tiles[idx] = tag;
                    fluid[idx] = liq;
                    frozen[idx] = 0;
                  }};
                  const sx = wrapX(data.spawn_x + 4);
                  const fy = data.origin_surface_y[sx];
                  for (let dx = -2; dx <= 20; dx += 1) {{
                    for (let y = fy - 4; y <= fy - 1; y += 1) setTile(sx + dx, y, 0, 0);
                    setTile(sx + dx, fy, 14, 0);
                    setTile(sx + dx, fy - 1, 96, 0);
                  }}
                  data.tiles_rle_b64 = encodeRleB64(tiles);
                  data.fluid_rle_b64 = encodeRleB64(fluid);
                  data.frozen_fluid_rle_b64 = encodeRleB64(frozen);
                  data.vehicles = [];
                  data.creatures = [];
                  const bh = data.blockheads[0];
                  bh.x = sx + 0.5;
                  bh.y = fy;
                  bh.vx = 0; bh.vy = 0;
                  bh.activity = {{ kind: 'idle' }};
                  bh.action_queue = [];
                  bh.equipment = {{ head: null, torso: null, legs: null, feet: null }};
                  bh.inventory.slots = new Array(8).fill(null);
                  bh.inventory.slots[0] = {{ item: 'steam_locomotive', qty: 1, durability: null }};
                  bh.inventory.slots[1] = {{ item: 'coal', qty: 4, durability: null }};
                  bh.inventory.slots[2] = {{ item: 'passenger_car', qty: 1, durability: null }};
                  bh.inventory.slots[3] = {{ item: 'freight_car', qty: 1, durability: null }};
                  bh.selected_slot = 0;
                  data.camera_x = bh.x;
                  data.camera_y = bh.y - 1.0;
                  await writeSlot(db, 'seed:7103', data);
                  db.close();
                  return {{ startX: bh.x, worldW: w }};
                }}"""
            )
            self.assertIsNotNone(seeded_loco)
            assert seeded_loco is not None
            harness.boot_blockheads(session, _BASE_URL, seed=7103, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")

            loco_deploy = page.locator("#bhVehicleRow button", has_text="보트·열차 탑승/배치")
            self.assertTrue(harness.is_visible_within(loco_deploy, timeout_ms=2000))
            loco_deploy.click()
            page.wait_for_timeout(180)
            self.assertIn("탑승했습니다", (toast.text_content() or "").strip())

            refuel_btn = page.locator("#bhVehicleRow button", has_text="기관차 연료 보충")
            self.assertTrue(
                harness.is_visible_within(refuel_btn, timeout_ms=2000),
                "Steam Locomotive must render '기관차 연료 보충' button in #bhVehicleRow",
            )
            self.assertIn(
                "0/100",
                (refuel_btn.text_content() or ""),
                "fresh Steam Locomotive must display 0/100 fuel before refueling",
            )
            couple_btn = page.locator("#bhVehicleRow button", has_text="객차 연결")
            self.assertTrue(
                harness.is_visible_within(couple_btn, timeout_ms=2000),
                "carrying passenger_car beside/aboard Steam Locomotive must render '객차 연결' button",
            )
            freight_btn = page.locator("#bhVehicleRow button", has_text="화물칸 연결")
            self.assertTrue(
                harness.is_visible_within(freight_btn, timeout_ms=2000),
                "carrying freight_car beside/aboard Steam Locomotive must render '화물칸 연결' button",
            )

            # Verify WCAG 2.1 sRGB contrast, >= 44x44px touch targets, and 0 horizontal overflow
            # across Desktop (1280x720), Tablet (768x1024), and Mobile (390x844).
            for vw, vh in [(1280, 720), (768, 1024), (390, 844)]:
                page.set_viewport_size({"width": vw, "height": vh})
                page.wait_for_timeout(120)
                contrast = harness.audit_page_contrast(page)
                self.assertEqual(
                    contrast["failureCount"],
                    0,
                    f"Steam Locomotive controls introduced WCAG contrast failures at {vw}x{vh}: {contrast['failures']}",
                )
                btn_metrics = page.evaluate(
                    """() => {
                      const btns = Array.from(document.querySelectorAll('#bhVehicleRow button'));
                      return {
                        overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth,
                        sizes: btns.map((b) => {
                          const r = b.getBoundingClientRect();
                          return { text: b.textContent, w: r.width, h: r.height };
                        }),
                      };
                    }"""
                )
                self.assertFalse(
                    btn_metrics["overflow"],
                    f"Steam Locomotive row caused horizontal overflow at {vw}x{vh}",
                )
                for sz in btn_metrics["sizes"]:
                    self.assertGreaterEqual(sz["w"], 43.5, f"{vw}x{vh} button {sz} width < 44px")
                    self.assertGreaterEqual(sz["h"], 43.5, f"{vw}x{vh} button {sz} height < 44px")
            page.set_viewport_size({"width": 1280, "height": 720})
            page.wait_for_timeout(120)

            # Click refuel -> confirms refuel & updates fuel readout > 0
            refuel_btn.click()
            page.wait_for_timeout(180)
            self.assertIn("연료를 보충했습니다", (toast.text_content() or "").strip())
            self.assertIn(
                "25/100",
                (refuel_btn.text_content() or ""),
                "refueling Steam Locomotive with 1 Coal must update readout to 25/100",
            )

            # Couple passenger car & freight car
            couple_btn.click()
            page.wait_for_timeout(180)
            self.assertIn("객차를 연결했습니다", (toast.text_content() or "").strip())
            freight_btn.click()
            page.wait_for_timeout(180)
            self.assertIn("화물칸을 연결했습니다", (toast.text_content() or "").strip())

            # Hold KeyD to drive Steam Locomotive forward > 0.5 tiles
            page.evaluate("() => document.activeElement?.blur()")
            page.keyboard.down("KeyD")
            page.wait_for_timeout(450)
            page.keyboard.up("KeyD")
            page.wait_for_timeout(160)

            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            loco_after = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:7103');
                  db.close();
                  if (!rec || !rec.saveJson) return null;
                  const data = JSON.parse(rec.saveJson);
                  const v = data.vehicles[0];
                  return {{
                    x: v.x,
                    fuel: v.spec.fuel,
                    passengerCars: v.spec.passenger_cars,
                    freightCars: v.spec.freight_cars,
                  }};
                }}"""
            )
            self.assertIsNotNone(loco_after)
            assert loco_after is not None
            raw_dx = loco_after["x"] - seeded_loco["startX"]
            w = seeded_loco["worldW"]
            wrapped_dx = ((raw_dx + w * 0.5) % w) - w * 0.5
            self.assertGreater(
                wrapped_dx,
                0.5,
                f"refueled Steam Locomotive must drive forward > 0.5 tiles on KeyD (dx={wrapped_dx:.3f})",
            )
            self.assertGreater(loco_after["fuel"], 0.0, "refueled Steam Locomotive must retain positive fuel")
            self.assertEqual(loco_after["passengerCars"], 1, "coupled passenger car must persist in save")
            self.assertEqual(loco_after["freightCars"], 1, "coupled freight car must persist in save")

            session.assert_clean_runtime(self)

    def test_t5_r10_steam_generator_fuel_and_freight_car_cargo_ui(self) -> None:
        seed_helpers_js = """
          const decodeRleB64 = (b64, expectedLen) => {
            const bin = atob(b64);
            const out = new Uint8Array(expectedLen);
            let pos = 0;
            for (let i = 0; i < bin.length; i += 2) {
              const run = bin.charCodeAt(i);
              const val = bin.charCodeAt(i + 1);
              out.fill(val, pos, pos + run);
              pos += run;
            }
            return out;
          };
          const encodeRleB64 = (arr) => {
            const chunks = [];
            let i = 0;
            while (i < arr.length) {
              const val = arr[i];
              let run = 1;
              while (i + run < arr.length && arr[i + run] === val && run < 255) {
                run += 1;
              }
              chunks.push(run, val);
              i += run;
            }
            let bin = '';
            for (let k = 0; k < chunks.length; k += 8192) {
              bin += String.fromCharCode(...chunks.slice(k, k + 8192));
            }
            return btoa(bin);
          };
          const openDb = () => new Promise((res, rej) => {
            const req = indexedDB.open('blockheads_classic_db', 1);
            req.onsuccess = () => res(req.result);
            req.onerror = () => rej(req.error);
          });
          const readSlot = async (db, key) => new Promise((res, rej) => {
            const tx = db.transaction('worlds', 'readonly');
            const req = tx.objectStore('worlds').get(key);
            req.onsuccess = () => res(req.result);
            req.onerror = () => rej(req.error);
          });
          const writeSlot = async (db, key, data) => new Promise((res, rej) => {
            const tx = db.transaction('worlds', 'readwrite');
            tx.objectStore('worlds').put({ key, saveJson: JSON.stringify(data), updatedAt: Date.now() });
            tx.oncomplete = () => res(true);
            tx.onerror = () => rej(tx.error);
          });
        """

        # (a) Night-time (0W solar) placed SteamGenerator wired to ElectricFurnace:
        #     - #bhGearStrip visible with '증기 발전기 연료 보충' even with zero gear & no vehicles.
        #     - Empty inv emits honest Korean no-fuel toast without throwing.
        #     - With Coal in inv, clicking loads fuel, powers ElectricFurnace (#bhCraftPowerTag
        #       flips '전력 필요' -> '전력 공급 중'), and keeps SteamGenerator tile intact.
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=10101, timeout_ms=_boot_timeout_ms())
            page = session.page
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)

            seeded_empty = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:10101');
                  if (!rec || !rec.saveJson) {{ db.close(); return null; }}
                  const data = JSON.parse(rec.saveJson);
                  const w = data.width, h = data.height, n = w * h;
                  const tiles = decodeRleB64(data.tiles_rle_b64, n);
                  const fluid = decodeRleB64(data.fluid_rle_b64, n);
                  const frozen = decodeRleB64(data.frozen_fluid_rle_b64, n);
                  const wires = decodeRleB64(data.wire_flags_rle_b64, n);
                  const wrapX = (x) => ((x % w) + w) % w;
                  const setTile = (x, y, tag) => {{
                    const idx = y * w + wrapX(x);
                    tiles[idx] = tag;
                    fluid[idx] = 0;
                    frozen[idx] = 0;
                  }};
                  const sx = wrapX(data.spawn_x + 5);
                  const fy = data.origin_surface_y[sx];
                  for (let dx = -3; dx <= 5; dx += 1) {{
                    for (let y = fy - 4; y <= fy - 1; y += 1) {{
                      setTile(sx + dx, y, 0);
                      wires[y * w + wrapX(sx + dx)] = 0;
                    }}
                    setTile(sx + dx, fy, 14);
                  }}
                  const genX = wrapX(sx + 1);
                  const efX = wrapX(sx + 2);
                  const stY = fy - 1;
                  setTile(genX, stY, 93);
                  setTile(efX, stY, 89);
                  wires[stY * w + genX] = 0x01;
                  wires[stY * w + efX] = 0x01;
                  data.tiles_rle_b64 = encodeRleB64(tiles);
                  data.fluid_rle_b64 = encodeRleB64(fluid);
                  data.frozen_fluid_rle_b64 = encodeRleB64(frozen);
                  data.wire_flags_rle_b64 = encodeRleB64(wires);
                  data.steam_generators = [];
                  data.flywheels = [];
                  data.vehicles = [];
                  data.creatures = [];
                  data.time_of_day = 0.0;
                  const bh = data.blockheads[0];
                  bh.x = sx + 0.5;
                  bh.y = fy;
                  bh.vx = 0; bh.vy = 0;
                  bh.activity = {{ kind: 'idle' }};
                  bh.action_queue = [];
                  bh.active_station = {{ kind: 'electric_furnace', pos: {{ x: efX, y: stY }} }};
                  bh.equipment = {{ head: null, torso: null, legs: null, feet: null }};
                  bh.inventory.slots = new Array(8).fill(null);
                  bh.selected_slot = null;
                  data.camera_x = bh.x;
                  data.camera_y = bh.y - 1.0;
                  await writeSlot(db, 'seed:10101', data);
                  db.close();
                  return {{ genX, efX, stY }};
                }}"""
            )
            self.assertIsNotNone(seeded_empty)
            assert seeded_empty is not None

            harness.boot_blockheads(session, _BASE_URL, seed=10101, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")
            gear_strip = page.locator("#bhGearStrip")
            power_tag = page.locator("#bhCraftPowerTag")

            self.assertTrue(
                harness.is_visible_within(gear_strip, timeout_ms=2000),
                "#bhGearStrip must be visible beside placed SteamGenerator even with zero gear/vehicles",
            )
            gen_btn = page.locator("#bhVehicleRow button", has_text="증기 발전기 연료 보충")
            self.assertTrue(
                harness.is_visible_within(gen_btn, timeout_ms=2000),
                "'증기 발전기 연료 보충' button must appear in #bhVehicleRow",
            )
            self.assertIn("(0)", (gen_btn.text_content() or ""))
            self.assertTrue(harness.is_visible_within(power_tag, timeout_ms=2000))
            self.assertEqual((power_tag.text_content() or "").strip(), "전력 필요")

            # Empty inventory click emits honest Korean no-fuel toast without throwing
            gen_btn.click()
            page.wait_for_timeout(160)
            self.assertEqual(
                (toast.text_content() or "").strip(),
                "증기 발전기 연료(석탄·목탄·석유)가 없습니다.",
            )

            # Give Coal in IndexedDB and reload to verify live fueling + powering ElectricFurnace
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)
            added_coal = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:10101');
                  if (!rec || !rec.saveJson) {{ db.close(); return false; }}
                  const data = JSON.parse(rec.saveJson);
                  data.time_of_day = 0.0;
                  data.blockheads[0].inventory.slots[0] = {{ item: 'coal', qty: 3, durability: null }};
                  data.blockheads[0].selected_slot = 0;
                  await writeSlot(db, 'seed:10101', data);
                  db.close();
                  return true;
                }}"""
            )
            self.assertTrue(added_coal)

            harness.boot_blockheads(session, _BASE_URL, seed=10101, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")
            power_tag = page.locator("#bhCraftPowerTag")
            gen_btn = page.locator("#bhVehicleRow button", has_text="증기 발전기 연료 보충")
            self.assertTrue(harness.is_visible_within(gen_btn, timeout_ms=2000))
            self.assertEqual((power_tag.text_content() or "").strip(), "전력 필요")

            # Check WCAG contrast, touch target size >= 44x44px, and 0 horizontal overflow across 3 viewports
            for vw, vh in [(1280, 720), (768, 1024), (390, 844)]:
                page.set_viewport_size({"width": vw, "height": vh})
                page.wait_for_timeout(120)
                contrast = harness.audit_page_contrast(page)
                self.assertEqual(
                    contrast["failureCount"],
                    0,
                    f"Steam Generator UI introduced WCAG contrast failures at {vw}x{vh}: {contrast['failures']}",
                )
                metrics = page.evaluate(
                    """() => {
                      const btns = Array.from(document.querySelectorAll('#bhVehicleRow button'));
                      return {
                        overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth,
                        sizes: btns.map((b) => {
                          const r = b.getBoundingClientRect();
                          return { text: b.textContent, w: r.width, h: r.height };
                        }),
                      };
                    }"""
                )
                self.assertFalse(metrics["overflow"], f"Steam Generator row overflowed at {vw}x{vh}")
                for sz in metrics["sizes"]:
                    self.assertGreaterEqual(sz["w"], 43.5, f"{vw}x{vh} button {sz} width < 44px")
                    self.assertGreaterEqual(sz["h"], 43.5, f"{vw}x{vh} button {sz} height < 44px")
            page.set_viewport_size({"width": 1280, "height": 720})
            page.wait_for_timeout(120)

            # Click to load 1 Coal into SteamGenerator -> powers ElectricFurnace at night (0W solar)
            gen_btn.click()
            page.wait_for_timeout(350)
            self.assertIn("연료를 보충했습니다.", (toast.text_content() or "").strip())
            self.assertEqual(
                (power_tag.text_content() or "").strip(),
                "전력 공급 중",
                "loading Coal into SteamGenerator must power wired ElectricFurnace at night",
            )
            self.assertIn("(1)", (gen_btn.text_content() or ""))

            # Verify SteamGenerator tile (93) remains intact and Coal persisted in generator hopper
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            gen_after = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:10101');
                  db.close();
                  if (!rec || !rec.saveJson) return null;
                  const data = JSON.parse(rec.saveJson);
                  const w = data.width, h = data.height;
                  const tiles = decodeRleB64(data.tiles_rle_b64, w * h);
                  const gx = {seeded_empty['genX']};
                  const gy = {seeded_empty['stY']};
                  return {{
                    tileAtGen: tiles[gy * w + gx],
                    genCount: (data.steam_generators || []).length,
                    coalInGen: (data.steam_generators || []).reduce((acc, g) => acc + (g.state?.coal || 0), 0),
                  }};
                }}"""
            )
            self.assertIsNotNone(gen_after)
            assert gen_after is not None
            self.assertEqual(gen_after["tileAtGen"], 93, "SteamGenerator tile must stay intact after fueling")
            self.assertGreaterEqual(gen_after["coalInGen"], 1)
            session.assert_clean_runtime(self)

        # (b) Coupled Freight Car (freight_cars == 1) on flat Steel Rails:
        #     - '화물칸 적재함' button appears in #bhVehicleRow.
        #     - Opens #bhChestModal titled '화물칸 적재함'.
        #     - Depositing & withdrawing Diamonds via train_cargo_transfer updates counts & persists.
        #     - WCAG 2.1 sRGB contrast, >= 44x44px touch targets, and 0 horizontal overflow across
        #       1280x720, 768x1024, and 390x844.
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=10102, timeout_ms=_boot_timeout_ms())
            page = session.page
            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            page = harness.goto_page(session, f"{_BASE_URL}/api/health", timeout_ms=_boot_timeout_ms())
            page.wait_for_timeout(150)

            seeded_freight = page.evaluate(
                f"""async () => {{
                  {seed_helpers_js}
                  const db = await openDb();
                  const rec = await readSlot(db, 'seed:10102');
                  if (!rec || !rec.saveJson) {{ db.close(); return false; }}
                  const data = JSON.parse(rec.saveJson);
                  const w = data.width, h = data.height, n = w * h;
                  const tiles = decodeRleB64(data.tiles_rle_b64, n);
                  const fluid = decodeRleB64(data.fluid_rle_b64, n);
                  const frozen = decodeRleB64(data.frozen_fluid_rle_b64, n);
                  const wrapX = (x) => ((x % w) + w) % w;
                  const setTile = (x, y, tag) => {{
                    const idx = y * w + wrapX(x);
                    tiles[idx] = tag;
                    fluid[idx] = 0;
                    frozen[idx] = 0;
                  }};
                  const sx = wrapX(data.spawn_x + 4);
                  const fy = data.origin_surface_y[sx];
                  for (let dx = -2; dx <= 12; dx += 1) {{
                    for (let y = fy - 4; y <= fy - 1; y += 1) setTile(sx + dx, y, 0);
                    setTile(sx + dx, fy, 14);
                    setTile(sx + dx, fy - 1, 96);
                  }}
                  data.tiles_rle_b64 = encodeRleB64(tiles);
                  data.fluid_rle_b64 = encodeRleB64(fluid);
                  data.frozen_fluid_rle_b64 = encodeRleB64(frozen);
                  data.vehicles = [];
                  data.creatures = [];
                  const bh = data.blockheads[0];
                  bh.x = sx + 0.5;
                  bh.y = fy;
                  bh.vx = 0; bh.vy = 0;
                  bh.activity = {{ kind: 'idle' }};
                  bh.action_queue = [];
                  bh.equipment = {{ head: null, torso: null, legs: null, feet: null }};
                  bh.inventory.slots = new Array(8).fill(null);
                  bh.inventory.slots[0] = {{ item: 'steam_locomotive', qty: 1, durability: null }};
                  bh.inventory.slots[1] = {{ item: 'freight_car', qty: 1, durability: null }};
                  bh.inventory.slots[2] = {{ item: 'diamond', qty: 5, durability: null }};
                  bh.selected_slot = 0;
                  data.camera_x = bh.x;
                  data.camera_y = bh.y - 1.0;
                  await writeSlot(db, 'seed:10102', data);
                  db.close();
                  return true;
                }}"""
            )
            self.assertTrue(seeded_freight)

            harness.boot_blockheads(session, _BASE_URL, seed=10102, timeout_ms=_boot_timeout_ms())
            page = session.page
            toast = harness.seam(page, "bh-toast", "#bhToast")

            deploy_btn = page.locator("#bhVehicleRow button", has_text="보트·열차 탑승/배치")
            self.assertTrue(harness.is_visible_within(deploy_btn, timeout_ms=2000))
            deploy_btn.click()
            page.wait_for_timeout(160)

            couple_freight_btn = page.locator("#bhVehicleRow button", has_text="화물칸 연결")
            self.assertTrue(harness.is_visible_within(couple_freight_btn, timeout_ms=2000))
            couple_freight_btn.click()
            page.wait_for_timeout(180)
            self.assertIn("화물칸을 연결했습니다", (toast.text_content() or "").strip())

            cargo_btn = page.locator("#bhVehicleRow button", has_text="화물칸 적재함")
            self.assertTrue(
                harness.is_visible_within(cargo_btn, timeout_ms=2000),
                "'화물칸 적재함' button must appear in #bhVehicleRow after coupling Freight Car",
            )
            self.assertIn("(0/8)", (cargo_btn.text_content() or ""))

            cargo_btn.click()
            chest_modal = harness.seam(page, "bh-chest-modal")
            self.assertTrue(
                harness.is_visible_within(chest_modal, timeout_ms=2000),
                "clicking '화물칸 적재함' must open #bhChestModal",
            )
            self.assertEqual((page.locator("#bhChestTitle").text_content() or "").strip(), "화물칸 적재함")
            self.assertEqual((page.locator("#bhChestCapTag").text_content() or "").strip(), "0 / 8")

            # Deposit 1 Diamond, then deposit all remaining Diamonds
            inv_diamond_row = page.locator("#bhChestInvSlots .bh-transfer-row", has_text="다이아몬드")
            self.assertTrue(harness.is_visible_within(inv_diamond_row, timeout_ms=2000))
            inv_diamond_row.locator("button", has_text="1개 보관").click()
            page.wait_for_timeout(160)
            self.assertEqual((page.locator("#bhChestCapTag").text_content() or "").strip(), "1 / 8")
            self.assertIn("다이아몬드 ×1", (page.locator("#bhChestSlots").inner_text() or ""))

            inv_diamond_row.locator("button", has_text="전체 보관").click()
            page.wait_for_timeout(160)
            self.assertIn("다이아몬드 ×5", (page.locator("#bhChestSlots").inner_text() or ""))

            # Audit WCAG 2.1 sRGB contrast, >= 44x44px touch targets, and 0 horizontal overflow
            # with the populated Freight Car cargo modal open across 1280x720, 768x1024, 390x844.
            for vw, vh in [(1280, 720), (768, 1024), (390, 844)]:
                page.set_viewport_size({"width": vw, "height": vh})
                page.wait_for_timeout(120)
                contrast = harness.audit_page_contrast(page)
                self.assertEqual(
                    contrast["failureCount"],
                    0,
                    f"Freight Car cargo modal WCAG contrast failures at {vw}x{vh}: {contrast['failures']}",
                )
                modal_metrics = page.evaluate(
                    """() => {
                      const btns = Array.from(document.querySelectorAll('#bhChestModal button'));
                      return {
                        overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth,
                        sizes: btns.map((b) => {
                          const r = b.getBoundingClientRect();
                          return { text: b.textContent, w: r.width, h: r.height };
                        }),
                      };
                    }"""
                )
                self.assertFalse(modal_metrics["overflow"], f"Freight Car modal overflowed at {vw}x{vh}")
                for sz in modal_metrics["sizes"]:
                    self.assertGreaterEqual(sz["w"], 43.5, f"{vw}x{vh} modal button {sz} width < 44px")
                    self.assertGreaterEqual(sz["h"], 43.5, f"{vw}x{vh} modal button {sz} height < 44px")
            page.set_viewport_size({"width": 1280, "height": 720})
            page.wait_for_timeout(120)

            # Withdraw 1 Diamond -> 4 remain in cargo, 1 returns to inventory
            cargo_diamond_row = page.locator("#bhChestSlots .bh-transfer-row", has_text="다이아몬드")
            cargo_diamond_row.locator("button", has_text="1개 꺼내기").click()
            page.wait_for_timeout(160)
            self.assertIn("다이아몬드 ×4", (page.locator("#bhChestSlots").inner_text() or ""))
            self.assertIn("다이아몬드 ×1", (page.locator("#bhChestInvSlots").inner_text() or ""))

            # Close modal -> button shows (1/8) -> persist & reload -> cargo survives!
            page.locator("#bhCloseChestBtn").click()
            page.wait_for_timeout(160)
            self.assertFalse(chest_modal.is_visible())
            self.assertIn("(1/8)", (cargo_btn.text_content() or ""))

            page.evaluate("() => window.dispatchEvent(new Event('pagehide'))")
            page.wait_for_timeout(350)
            harness.reload_blockheads(session, timeout_ms=_boot_timeout_ms())
            page = session.page
            cargo_btn_reloaded = page.locator("#bhVehicleRow button", has_text="화물칸 적재함")
            self.assertTrue(harness.is_visible_within(cargo_btn_reloaded, timeout_ms=2000))
            self.assertIn("(1/8)", (cargo_btn_reloaded.text_content() or ""))
            cargo_btn_reloaded.click()
            self.assertTrue(harness.is_visible_within(harness.seam(page, "bh-chest-modal"), timeout_ms=2000))
            self.assertIn("다이아몬드 ×4", (page.locator("#bhChestSlots").inner_text() or ""))

            # Withdraw all remaining Diamonds ('전체 꺼내기') -> cargo becomes empty (0/8)
            page.locator("#bhChestSlots .bh-transfer-row", has_text="다이아몬드").locator(
                "button", has_text="전체 꺼내기"
            ).click()
            page.wait_for_timeout(160)
            self.assertEqual((page.locator("#bhChestCapTag").text_content() or "").strip(), "0 / 8")
            self.assertIn("화물칸이 비어 있습니다.", (page.locator("#bhChestSlots").inner_text() or ""))
            self.assertIn("다이아몬드 ×5", (page.locator("#bhChestInvSlots").inner_text() or ""))

            page.locator("#bhCloseChestBtn").click()
            page.wait_for_timeout(120)
            session.assert_clean_runtime(self)


if __name__ == "__main__":
    unittest.main()


