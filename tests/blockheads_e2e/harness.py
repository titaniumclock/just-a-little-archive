"""Live server harness, headless Chromium WebGL2 runner, Pillow GPU pixel probes,
WCAG 2.1 sRGB contrast evaluator, and stdlib HTTP client for Blockheads E2E tests.
"""

from __future__ import annotations

import atexit
from contextlib import contextmanager
from dataclasses import dataclass, field
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import signal
import socket
import subprocess
import tempfile
import time
from typing import Any, Iterator
import urllib.error
import urllib.request

from PIL import Image, ImageChops, ImageStat
from playwright.sync_api import (
    Browser,
    BrowserContext,
    ConsoleMessage,
    Locator,
    Page,
    Playwright,
    Request,
    Response,
    TimeoutError as PlaywrightTimeoutError,
    sync_playwright,
)

DEFAULT_BOOT_TIMEOUT_MS = 20_000
DEFAULT_SEAM_TIMEOUT_MS = 1_500
HEALTH_POLL_TIMEOUT_SEC = 15.0
SIG_TERM_WAIT_SEC = 5.0
SIG_KILL_WAIT_SEC = 3.0

Rgba = tuple[float, float, float, float]
Rgb = tuple[float, float, float]


@dataclass(frozen=True)
class E2EConfig:
    """Resolved runtime configuration for server lifecycle and artifact output."""

    repo_root: Path
    base_url: str | None = None
    screenshots_dir: Path | None = None
    server_bin: Path | None = None
    boot_timeout_ms: int = DEFAULT_BOOT_TIMEOUT_MS

    @classmethod
    def from_env(cls) -> E2EConfig:
        repo_root = Path(__file__).resolve().parents[2]
        raw_base = os.environ.get("E2E_BASE_URL", "").strip()
        raw_shots = os.environ.get("E2E_SCREENSHOTS_DIR", "").strip()
        raw_bin = os.environ.get("E2E_SERVER_BIN", "").strip()
        raw_timeout = os.environ.get("E2E_BOOT_TIMEOUT_MS", "").strip()

        boot_timeout_ms = DEFAULT_BOOT_TIMEOUT_MS
        if raw_timeout:
            boot_timeout_ms = int(raw_timeout)

        return cls(
            repo_root=repo_root,
            base_url=raw_base.rstrip("/") if raw_base else None,
            screenshots_dir=Path(raw_shots) if raw_shots else None,
            server_bin=Path(raw_bin) if raw_bin else None,
            boot_timeout_ms=boot_timeout_ms,
        )


@dataclass(frozen=True)
class HttpResponse:
    """Stdlib HTTP response preserving raw bytes alongside lowercased headers."""

    status: int
    headers: dict[str, str]
    body: bytes

    def header(self, name: str, default: str | None = None) -> str | None:
        return self.headers.get(name.lower(), default)

    def decoded_body(self) -> bytes:
        encoding = (self.header("content-encoding") or "").strip().lower()
        if not encoding or encoding == "identity":
            return self.body
        if encoding == "gzip":
            return gzip.decompress(self.body)
        raise ValueError(f"unsupported Content-Encoding for stdlib decoding: {encoding!r}")

    def text(self, encoding: str = "utf-8") -> str:
        return self.decoded_body().decode(encoding)

    def json(self) -> Any:
        return json.loads(self.text())


def http_request(
    url: str,
    *,
    method: str = "GET",
    headers: dict[str, str] | None = None,
    data: bytes | None = None,
    timeout: float = 10.0,
) -> HttpResponse:
    req_headers: dict[str, str] = {"Accept-Encoding": "identity"}
    if headers:
        req_headers.update(headers)

    req = urllib.request.Request(url, data=data, headers=req_headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw_headers = {k.lower(): v for k, v in resp.headers.items()}
            return HttpResponse(status=int(resp.status), headers=raw_headers, body=resp.read())
    except urllib.error.HTTPError as err:
        raw_headers = {k.lower(): v for k, v in err.headers.items()} if err.headers else {}
        body = err.read() if err.fp is not None else b""
        return HttpResponse(status=int(err.code), headers=raw_headers, body=body)


def http_get(
    base_url: str,
    path: str,
    *,
    accept_encoding: str = "identity",
    if_none_match: str | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 10.0,
) -> HttpResponse:
    req_headers: dict[str, str] = {"Accept-Encoding": accept_encoding}
    if if_none_match is not None:
        req_headers["If-None-Match"] = if_none_match
    if headers:
        req_headers.update(headers)
    url = f"{base_url.rstrip('/')}{path}"
    return http_request(url, method="GET", headers=req_headers, timeout=timeout)


def http_post_raw(
    base_url: str,
    path: str,
    body: bytes,
    *,
    content_type: str = "application/json",
    headers: dict[str, str] | None = None,
    timeout: float = 10.0,
) -> HttpResponse:
    req_headers: dict[str, str] = {
        "Content-Type": content_type,
        "Accept-Encoding": "identity",
    }
    if headers:
        req_headers.update(headers)
    url = f"{base_url.rstrip('/')}{path}"
    return http_request(url, method="POST", headers=req_headers, data=body, timeout=timeout)


def http_post_json(
    base_url: str,
    path: str,
    payload: dict[str, Any],
    *,
    headers: dict[str, str] | None = None,
    timeout: float = 10.0,
) -> HttpResponse:
    encoded = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    return http_post_raw(base_url, path, encoded, headers=headers, timeout=timeout)


def synthetic_ip_headers(tag: str) -> dict[str, str]:
    """Derives a deterministic synthetic RFC1918 X-Forwarded-For IP per test case.

    archive-server enforces 20 score POSTs per 60s per client IP and inspects
    X-Forwarded-For before peer address, so isolating each POST test prevents
    cross-test rate-limit interference.
    """
    digest = hashlib.sha256(tag.encode("utf-8")).digest()
    octet_b = 1 + (digest[0] % 250)
    octet_c = 1 + (digest[1] % 250)
    octet_d = 1 + (digest[2] % 250)
    return {"X-Forwarded-For": f"10.{octet_b}.{octet_c}.{octet_d}"}


def make_score_payload(
    *,
    nickname: str,
    days_survived: int,
    blocks_mined: int = 40,
    ores_smelted: int = 4,
    items_crafted: int = 6,
    deepest_depth: int = 12,
    mobs_defeated: int = 1,
    bench_tier: int = 2,
    custom_rules_enabled: bool | None = None,
) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "nickname": nickname,
        "daysSurvived": days_survived,
        "blocksMined": blocks_mined,
        "oresSmelted": ores_smelted,
        "itemsCrafted": items_crafted,
        "deepestDepth": deepest_depth,
        "mobsDefeated": mobs_defeated,
        "benchTier": bench_tier,
    }
    if custom_rules_enabled is not None:
        payload["customRulesEnabled"] = custom_rules_enabled
    return payload


def _reserve_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def verify_wasm_pkg_present(repo_root: Path) -> None:
    """Verifies compiled Blockheads WASM pkg artifacts exist and are non-empty.

    StaticAssets::load skips registering WASM entries when pkg/ artifacts are
    missing, which otherwise surfaces later as opaque 404 errors during boot.
    """
    pkg_dir = repo_root / "games/blockheads/web/pkg"
    required = (
        pkg_dir / "game_blockheads_wasm.js",
        pkg_dir / "game_blockheads_wasm_bg.wasm",
    )
    invalid = [str(p) for p in required if not p.is_file() or p.stat().st_size <= 0]
    if invalid:
        raise RuntimeError(
            "Missing or empty compiled Blockheads WASM pkg artifacts required by archive-server: "
            + ", ".join(invalid)
        )


class ArchiveServerProcess:
    """Managed local archive-server subprocess bound to an ephemeral loopback port."""

    def __init__(self, config: E2EConfig | None = None) -> None:
        self.config = config or E2EConfig.from_env()
        self.port: int | None = None
        self.base_url: str | None = None
        self._proc: subprocess.Popen[bytes] | None = None
        self._log_file: Any | None = None
        self._cached_log_tail: str = ""
        self._atexit_registered: bool = False

    def _resolve_binary(self) -> Path:
        if self.config.server_bin is not None:
            if not self.config.server_bin.is_file():
                raise FileNotFoundError(
                    f"explicit E2E_SERVER_BIN does not exist: {self.config.server_bin}"
                )
            return self.config.server_bin

        release_bin = self.config.repo_root / "target/release/just-a-little-archive"
        if release_bin.is_file():
            return release_bin

        debug_bin = self.config.repo_root / "target/debug/just-a-little-archive"
        if debug_bin.is_file():
            return debug_bin

        subprocess.run(
            ["cargo", "build", "-p", "archive-server"],
            cwd=str(self.config.repo_root),
            check=True,
        )
        if not debug_bin.is_file():
            raise FileNotFoundError(
                f"cargo build -p archive-server completed without producing {debug_bin}"
            )
        return debug_bin

    def _preflight_wasm_pkg(self) -> None:
        verify_wasm_pkg_present(self.config.repo_root)

    def start(self) -> str:
        if self._proc is not None and self._proc.poll() is None and self.base_url is not None:
            return self.base_url

        self._preflight_wasm_pkg()
        binary = self._resolve_binary()

        last_error: Exception | None = None
        for attempt in range(2):
            port = _reserve_free_port()
            try:
                self._spawn_on_port(binary, port)
                self._wait_for_health(port)
                self.port = port
                self.base_url = f"http://127.0.0.1:{port}"
                return self.base_url
            except Exception as err:
                last_error = err
                self.stop()
                if attempt == 0:
                    continue
                raise

        raise RuntimeError(f"failed to start archive-server: {last_error}")

    def _spawn_on_port(self, binary: Path, port: int) -> None:
        env = os.environ.copy()
        env["HOST"] = "127.0.0.1"
        env["PORT"] = str(port)
        env["DB_PATH"] = ":memory:"
        env["WEB_ROOT"] = str(self.config.repo_root)
        env["RUST_LOG"] = env.get("RUST_LOG", "info")

        # Redirect combined output to a real temporary file rather than a pipe so
        # verbose server logs can never fill the 64 KiB kernel buffer and deadlock.
        self._log_file = tempfile.TemporaryFile(mode="w+b")
        self._cached_log_tail = ""
        self._proc = subprocess.Popen(
            [str(binary)],
            cwd=str(self.config.repo_root),
            env=env,
            stdout=self._log_file,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        if not self._atexit_registered:
            atexit.register(self.stop)
            self._atexit_registered = True

    def _wait_for_health(self, port: int) -> None:
        health_url = f"http://127.0.0.1:{port}/api/health"
        deadline = time.monotonic() + HEALTH_POLL_TIMEOUT_SEC
        while time.monotonic() < deadline:
            if self._proc is not None and self._proc.poll() is not None:
                code = self._proc.returncode
                tail = self.read_log_tail()
                raise RuntimeError(
                    f"archive-server exited prematurely (code={code}) on port {port}\n"
                    f"--- server log tail ---\n{tail}"
                )
            try:
                resp = http_request(health_url, method="GET", timeout=1.0)
                if resp.status == 200 and resp.json().get("ok") is True:
                    return
            except Exception:
                pass
            time.sleep(0.05)

        tail = self.read_log_tail()
        raise RuntimeError(
            f"archive-server did not pass /api/health within {HEALTH_POLL_TIMEOUT_SEC:.1f}s "
            f"on port {port}\n--- server log tail ---\n{tail}"
        )

    def read_log_tail(self, max_bytes: int = 8192) -> str:
        if self._log_file is None:
            return self._cached_log_tail
        try:
            self._log_file.flush()
            self._log_file.seek(0, os.SEEK_END)
            size = self._log_file.tell()
            self._log_file.seek(max(0, size - max_bytes), os.SEEK_SET)
            raw = self._log_file.read()
            self._cached_log_tail = raw.decode("utf-8", errors="replace")
            return self._cached_log_tail
        except Exception:
            return self._cached_log_tail

    def stop(self) -> None:
        proc = self._proc
        self._proc = None
        if proc is not None:
            if proc.poll() is None:
                try:
                    os.killpg(proc.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
                try:
                    proc.wait(timeout=SIG_TERM_WAIT_SEC)
                except subprocess.TimeoutExpired:
                    try:
                        os.killpg(proc.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    try:
                        proc.wait(timeout=SIG_KILL_WAIT_SEC)
                    except subprocess.TimeoutExpired:
                        pass
            else:
                try:
                    proc.wait(timeout=0.5)
                except Exception:
                    pass

        if self._log_file is not None:
            self.read_log_tail()
            try:
                self._log_file.close()
            except Exception:
                pass
            self._log_file = None

        self.port = None
        self.base_url = None
        if self._atexit_registered:
            try:
                atexit.unregister(self.stop)
            except Exception:
                pass
            self._atexit_registered = False

    def __enter__(self) -> ArchiveServerProcess:
        self.start()
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.stop()


@contextmanager
def acquire_base_url(config: E2EConfig | None = None) -> Iterator[str]:
    cfg = config or E2EConfig.from_env()
    if cfg.base_url:
        yield cfg.base_url
        return
    with ArchiveServerProcess(cfg) as server:
        assert server.base_url is not None
        yield server.base_url


@dataclass(frozen=True)
class BootInfo:
    """Observed metadata from a completed Blockheads WASM + wgpu page boot."""

    backend_badge: str
    boot_ms: float
    url: str


@dataclass
class PageSession:
    """Isolated BrowserContext + Page recording runtime errors and HTTP faults."""

    context: BrowserContext
    page: Page
    page_errors: list[str] = field(default_factory=list)
    console_errors: list[str] = field(default_factory=list)
    console_warnings: list[str] = field(default_factory=list)
    request_failures: list[str] = field(default_factory=list)
    http_errors: list[tuple[int, str]] = field(default_factory=list)
    _owner: BrowserSession | None = field(default=None, repr=False)
    _viewport: tuple[int, int] = field(default=(1280, 720), repr=False)
    _reduced_motion: str = field(default="no-preference", repr=False)
    _device_scale_factor: float = field(default=1.0, repr=False)
    _init_scripts: list[str] = field(default_factory=list, repr=False)

    def add_init_script(self, script: str) -> None:
        self._init_scripts.append(script)
        self.page.add_init_script(script)

    def assert_clean_runtime(self, test_case: Any) -> None:
        test_case.assertEqual(
            self.page_errors,
            [],
            f"unexpected uncaught pageerror(s): {self.page_errors}",
        )
        test_case.assertEqual(
            self.console_errors,
            [],
            f"unexpected console.error(s): {self.console_errors}",
        )
        test_case.assertEqual(
            self.request_failures,
            [],
            f"unexpected failed network request(s): {self.request_failures}",
        )
        test_case.assertEqual(
            self.http_errors,
            [],
            f"unexpected HTTP >= 400 response(s): {self.http_errors}",
        )


def _is_chromium_transport_crash(err: Exception) -> bool:
    msg = str(err)
    return (
        "Page crashed" in msg
        or "ERR_ABORTED" in msg
        or "TargetClosedError" in type(err).__name__
    )


class BrowserSession:
    """Reusable headless Chromium process creating isolated BrowserContexts per page.

    Headless Chromium's SwiftShader GPU process can destabilize after many
    sequential WebGL2 contexts in a single browser lifetime, so the session
    proactively recycles the browser every few pages while still sharing launch
    cost across tests.
    """

    MAX_PAGES_PER_BROWSER = 4

    def __init__(self) -> None:
        self._playwright: Playwright | None = None
        self._browser: Browser | None = None
        self._pages_opened: int = 0
        self._needs_recycle: bool = False
        self._atexit_registered: bool = False

    def _launch_browser(self) -> Browser:
        if self._playwright is None:
            self._playwright = sync_playwright().start()
        if not self._atexit_registered:
            atexit.register(self.close)
            self._atexit_registered = True
        # VM invariant: headless Chromium in this container uses WebGL2 reliably only
        # with default launch arguments. Passing --enable-unsafe-webgpu, Vulkan, or
        # explicit SwiftShader flags crashes chromium_headless_shell or aborts loads.
        self._browser = self._playwright.chromium.launch(headless=True, args=[])
        self._pages_opened = 0
        self._needs_recycle = False
        return self._browser

    def start(self) -> BrowserSession:
        if self._browser is None or not self._browser.is_connected():
            self._launch_browser()
        return self

    def recycle(self) -> None:
        if self._browser is not None:
            try:
                self._browser.close()
            except Exception:
                pass
            finally:
                self._browser = None
        self._pages_opened = 0
        self._needs_recycle = False

    def close(self) -> None:
        self.recycle()
        if self._playwright is not None:
            try:
                self._playwright.stop()
            except Exception:
                pass
            finally:
                self._playwright = None
        if self._atexit_registered:
            try:
                atexit.unregister(self.close)
            except Exception:
                pass
            self._atexit_registered = False

    def __enter__(self) -> BrowserSession:
        return self.start()

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()

    def _attach_listeners(self, session: PageSession) -> None:
        page = session.page

        def on_crash() -> None:
            self._needs_recycle = True

        def on_pageerror(err: Exception) -> None:
            session.page_errors.append(str(err))

        def on_console(msg: ConsoleMessage) -> None:
            if msg.type == "error":
                session.console_errors.append(msg.text)
            elif msg.type == "warning":
                session.console_warnings.append(msg.text)

        def on_requestfailed(req: Request) -> None:
            failure = req.failure or "unknown"
            session.request_failures.append(f"{req.method} {req.url}: {failure}")

        def on_response(resp: Response) -> None:
            if resp.status >= 400:
                session.http_errors.append((resp.status, resp.url))

        page.on("crash", on_crash)
        page.on("pageerror", on_pageerror)
        page.on("console", on_console)
        page.on("requestfailed", on_requestfailed)
        page.on("response", on_response)

    def _create_context_and_page(
        self,
        *,
        viewport: tuple[int, int],
        reduced_motion: str,
        device_scale_factor: float,
    ) -> tuple[BrowserContext, Page]:
        if (
            self._browser is None
            or not self._browser.is_connected()
            or self._needs_recycle
            or self._pages_opened >= self.MAX_PAGES_PER_BROWSER
        ):
            self.recycle()
            self._launch_browser()
        assert self._browser is not None
        self._pages_opened += 1

        width, height = viewport
        context = self._browser.new_context(
            viewport={"width": width, "height": height},
            reduced_motion=reduced_motion,
            device_scale_factor=device_scale_factor,
        )
        page = context.new_page()
        return context, page

    def _create_page_session(
        self,
        *,
        viewport: tuple[int, int],
        reduced_motion: str,
        device_scale_factor: float,
    ) -> PageSession:
        context, page = self._create_context_and_page(
            viewport=viewport,
            reduced_motion=reduced_motion,
            device_scale_factor=device_scale_factor,
        )
        session = PageSession(
            context=context,
            page=page,
            _owner=self,
            _viewport=viewport,
            _reduced_motion=reduced_motion,
            _device_scale_factor=device_scale_factor,
        )
        self._attach_listeners(session)
        return session

    def _replace_after_crash(self, session: PageSession) -> None:
        self.recycle()
        context, page = self._create_context_and_page(
            viewport=session._viewport,
            reduced_motion=session._reduced_motion,
            device_scale_factor=session._device_scale_factor,
        )
        for script in session._init_scripts:
            page.add_init_script(script)
        session.context = context
        session.page = page
        session.page_errors.clear()
        session.console_errors.clear()
        session.console_warnings.clear()
        session.request_failures.clear()
        session.http_errors.clear()
        self._attach_listeners(session)

    @contextmanager
    def open_page(
        self,
        *,
        viewport: tuple[int, int] = (1280, 720),
        reduced_motion: str = "no-preference",
        device_scale_factor: float = 1.0,
    ) -> Iterator[PageSession]:
        session = self._create_page_session(
            viewport=viewport,
            reduced_motion=reduced_motion,
            device_scale_factor=device_scale_factor,
        )
        try:
            yield session
        except Exception as err:
            if _is_chromium_transport_crash(err):
                self._needs_recycle = True
            raise
        finally:
            # Unload the active WebGL2/wgpu document cleanly before destroying the
            # page so chromium_headless_shell releases its GL context cleanly.
            try:
                if not session.page.is_closed():
                    session.page.goto("about:blank", wait_until="load", timeout=5_000)
            except Exception:
                self._needs_recycle = True
            try:
                if not session.page.is_closed():
                    session.page.close()
            except Exception:
                self._needs_recycle = True
            try:
                session.context.close()
            except Exception:
                self._needs_recycle = True


def seam(page: Page, testid: str, fallback_css: str | None = None) -> Locator:
    if fallback_css:
        return page.locator(f'[data-testid="{testid}"], {fallback_css}').first
    return page.locator(f'[data-testid="{testid}"]').first


def is_visible_within(locator: Locator, timeout_ms: int = DEFAULT_SEAM_TIMEOUT_MS) -> bool:
    try:
        locator.wait_for(state="visible", timeout=timeout_ms)
        return True
    except PlaywrightTimeoutError:
        return False


def is_attached_within(locator: Locator, timeout_ms: int = DEFAULT_SEAM_TIMEOUT_MS) -> bool:
    try:
        locator.wait_for(state="attached", timeout=timeout_ms)
        return True
    except PlaywrightTimeoutError:
        return False


def wait_frames(page: Page, count: int = 2) -> None:
    page.evaluate(
        """(frames) => new Promise((resolve) => {
            let left = Math.max(1, frames);
            function step() {
                left -= 1;
                if (left <= 0) resolve();
                else requestAnimationFrame(step);
            }
            requestAnimationFrame(step);
        })""",
        count,
    )


def _poll_until_booted(
    session: PageSession,
    url: str,
    *,
    t0: float,
    poll_timeout_sec: float,
) -> BootInfo | None:
    page = session.page
    badge_loc = seam(page, "bh-backend-badge", "#bhBackendBadge")
    overlay_loc = seam(page, "bh-overlay-msg", "#bhOverlayMsg")

    deadline = time.monotonic() + poll_timeout_sec
    while time.monotonic() < deadline:
        if badge_loc.count() > 0:
            last_badge = (badge_loc.text_content() or "").strip()
            if "초기화 실패" in last_badge:
                overlay_text = ""
                if overlay_loc.count() > 0:
                    overlay_text = (overlay_loc.text_content() or "").strip()
                raise AssertionError(
                    f"Blockheads WASM/wgpu initialization failed: badge={last_badge!r}, "
                    f"overlay={overlay_text!r}, console_errors={session.console_errors}"
                )
            overlay_hidden = overlay_loc.count() == 0 or not overlay_loc.is_visible()
            if last_badge.startswith("wgpu · ") and overlay_hidden:
                wait_frames(page, 2)
                elapsed_ms = (time.monotonic() - t0) * 1000.0
                return BootInfo(backend_badge=last_badge, boot_ms=elapsed_ms, url=url)
            if (
                time.monotonic() - t0 >= 1.0
                and session.request_failures
                and all("net::ERR_ABORTED" in f for f in session.request_failures)
            ):
                return None
        time.sleep(0.05)
    return None


def goto_page(
    session: PageSession,
    url: str,
    *,
    timeout_ms: int = DEFAULT_BOOT_TIMEOUT_MS,
) -> Page:
    try:
        session.page.goto(url, wait_until="domcontentloaded", timeout=timeout_ms)
    except Exception as err:
        if session._owner is not None and _is_chromium_transport_crash(err):
            session._owner._replace_after_crash(session)
            session.page.goto(url, wait_until="domcontentloaded", timeout=timeout_ms)
        else:
            raise
    return session.page


def boot_blockheads(
    session: PageSession,
    base_url: str,
    *,
    seed: int | None = 42,
    path: str = "/blockheads",
    timeout_ms: int = DEFAULT_BOOT_TIMEOUT_MS,
) -> BootInfo:
    base = base_url.rstrip("/")
    url = f"{base}{path}"
    if seed is not None:
        sep = "&" if "?" in url else "?"
        url = f"{url}{sep}seed={seed}"

    total_sec = timeout_ms / 1000.0
    first_poll_sec = min(10.0, total_sec * 0.5) if session._owner is not None else total_sec

    for attempt in range(2):
        t0 = time.monotonic()
        goto_page(session, url, timeout_ms=timeout_ms)

        poll_sec = first_poll_sec if attempt == 0 else max(8.0, total_sec - first_poll_sec)
        info = _poll_until_booted(session, url, t0=t0, poll_timeout_sec=poll_sec)
        if info is not None:
            return info

        # Recycle once on a silent SwiftShader WebGL2 startup wedge or Chromium
        # subresource net::ERR_ABORTED transport reset; never retry real JS,
        # console, HTTP, or non-aborted network errors.
        only_aborted_transport = all("net::ERR_ABORTED" in f for f in session.request_failures)
        recoverable_chromium_stall = (
            attempt == 0
            and session._owner is not None
            and not session.page_errors
            and not session.console_errors
            and not session.http_errors
            and only_aborted_transport
        )
        if recoverable_chromium_stall:
            session._owner._replace_after_crash(session)
            continue
        break

    badge_loc = seam(session.page, "bh-backend-badge", "#bhBackendBadge")
    last_badge = (badge_loc.text_content() or "").strip() if badge_loc.count() > 0 else ""
    raise AssertionError(
        f"Blockheads did not finish booting within {timeout_ms}ms: "
        f"badge={last_badge!r}, page_errors={session.page_errors}, "
        f"console_errors={session.console_errors}, "
        f"request_failures={session.request_failures}, http_errors={session.http_errors}"
    )


def reload_blockheads(
    session: PageSession,
    *,
    timeout_ms: int = DEFAULT_BOOT_TIMEOUT_MS,
) -> BootInfo:
    """Reloads Blockheads inside the same BrowserContext without wiping storage."""
    t0 = time.monotonic()
    prev_url = session.page.url
    session.page.reload(wait_until="domcontentloaded", timeout=timeout_ms)
    info = _poll_until_booted(
        session,
        session.page.url or prev_url,
        t0=t0,
        poll_timeout_sec=timeout_ms / 1000.0,
    )
    if info is not None:
        return info

    badge_loc = seam(session.page, "bh-backend-badge", "#bhBackendBadge")
    last_badge = (badge_loc.text_content() or "").strip() if badge_loc.count() > 0 else ""
    raise AssertionError(
        f"Blockheads did not finish reloading within {timeout_ms}ms: "
        f"badge={last_badge!r}, page_errors={session.page_errors}, "
        f"console_errors={session.console_errors}, "
        f"request_failures={session.request_failures}, http_errors={session.http_errors}"
    )


def read_queue_count(page: Page) -> int:
    """Reads the active Blockhead action queue count from DOM without silent fallback."""
    candidates = (
        page.locator('[data-testid="bh-queue-count"]').first,
        page.locator('[data-testid="bh-clear-queue-btn"]').first,
        page.locator("#bhClearQueueBtn").first,
    )
    observed: list[str] = []
    for loc in candidates:
        if loc.count() == 0:
            continue
        attr = loc.get_attribute("data-queue-count")
        if attr is not None and attr.strip().isdigit():
            return int(attr.strip())
        text = (loc.text_content() or "").strip()
        observed.append(text)
        paren_match = re.search(r"\((\d+)\)", text)
        if paren_match:
            return int(paren_match.group(1))
        digit_match = re.search(r"\b(\d+)\b", text)
        if digit_match:
            return int(digit_match.group(1))
    raise AssertionError(
        "Unable to observe Blockhead action queue count from "
        "[data-testid='bh-queue-count'], [data-testid='bh-clear-queue-btn'], "
        f"or #bhClearQueueBtn (observed={observed!r})"
    )


def capture_canvas_image(
    page: Page,
    selector: str = '[data-testid="bh-canvas"], #bhCanvas',
) -> Image.Image:
    # GPU WebGL2/WebGPU canvases clear their drawing buffer after presentation when
    # preserveDrawingBuffer is false, so compositor screenshots are the only reliable
    # opaque-box observation path.
    png_bytes = page.locator(selector).first.screenshot(type="png")
    with Image.open(io.BytesIO(png_bytes)) as opened:
        return opened.copy()


def count_unique_rgba(img: Image.Image) -> int:
    rgba = img.convert("RGBA")
    colors = rgba.getcolors(maxcolors=250_000)
    if colors is not None:
        return len(colors)
    return len(set(rgba.get_flattened_data()))


def _crop_vertical_band(img: Image.Image, y_start_frac: float, y_end_frac: float) -> Image.Image:
    width, height = img.size
    y0 = max(0, min(height - 1, int(round(height * y_start_frac))))
    y1 = max(y0 + 1, min(height, int(round(height * y_end_frac))))
    return img.crop((0, y0, width, y1))


def band_mean_luminance(img: Image.Image, y_start_frac: float, y_end_frac: float) -> float:
    cropped = _crop_vertical_band(img, y_start_frac, y_end_frac).convert("RGB")
    r_mean, g_mean, b_mean = ImageStat.Stat(cropped).mean
    return 0.2126 * r_mean + 0.7152 * g_mean + 0.0722 * b_mean


def band_luma_stddev(img: Image.Image, y_start_frac: float, y_end_frac: float) -> float:
    cropped = _crop_vertical_band(img, y_start_frac, y_end_frac).convert("L")
    return float(ImageStat.Stat(cropped).stddev[0])


def compute_mean_abs_pixel_diff(img_a: Image.Image, img_b: Image.Image) -> float:
    rgb_a = img_a.convert("RGB")
    rgb_b = img_b.convert("RGB")
    if rgb_a.size != rgb_b.size:
        rgb_b = rgb_b.resize(rgb_a.size, Image.Resampling.BILINEAR)
    diff = ImageChops.difference(rgb_a, rgb_b)
    return sum(ImageStat.Stat(diff).mean) / 3.0


def fraction_non_dark_pixels(img: Image.Image, threshold: int = 24) -> float:
    hist = img.convert("L").histogram()
    total = sum(hist)
    if total == 0:
        return 0.0
    clamped = max(0, min(255, threshold))
    non_dark = sum(hist[clamped:])
    return non_dark / float(total)


_RGB_FUNC_RE = re.compile(
    r"^rgba?\(\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)"
    r"(?:\s*[,/]\s*([0-9.]+%?))?\s*\)$",
    re.IGNORECASE,
)


def parse_css_color(raw: str) -> Rgba:
    text = raw.strip().lower()
    if text == "transparent":
        return (0.0, 0.0, 0.0, 0.0)
    if text.startswith("#"):
        hex_part = text[1:]
        if len(hex_part) == 3:
            r = int(hex_part[0] * 2, 16)
            g = int(hex_part[1] * 2, 16)
            b = int(hex_part[2] * 2, 16)
            return (float(r), float(g), float(b), 1.0)
        if len(hex_part) == 4:
            r = int(hex_part[0] * 2, 16)
            g = int(hex_part[1] * 2, 16)
            b = int(hex_part[2] * 2, 16)
            a = int(hex_part[3] * 2, 16) / 255.0
            return (float(r), float(g), float(b), a)
        if len(hex_part) == 6:
            r = int(hex_part[0:2], 16)
            g = int(hex_part[2:4], 16)
            b = int(hex_part[4:6], 16)
            return (float(r), float(g), float(b), 1.0)
        if len(hex_part) == 8:
            r = int(hex_part[0:2], 16)
            g = int(hex_part[2:4], 16)
            b = int(hex_part[4:6], 16)
            a = int(hex_part[6:8], 16) / 255.0
            return (float(r), float(g), float(b), a)

    match = _RGB_FUNC_RE.match(text)
    if match:
        r = float(match.group(1))
        g = float(match.group(2))
        b = float(match.group(3))
        alpha_raw = match.group(4)
        if alpha_raw is None:
            a = 1.0
        elif alpha_raw.endswith("%"):
            a = float(alpha_raw[:-1]) / 100.0
        else:
            a = float(alpha_raw)
        return (r, g, b, max(0.0, min(1.0, a)))

    raise ValueError(f"unsupported CSS color syntax: {raw!r}")


def alpha_composite(fg: Rgba, bg: Rgba) -> Rgba:
    fr, fg_c, fb, fa = fg
    br, bg_c, bb, ba = bg
    out_a = fa + ba * (1.0 - fa)
    if out_a <= 1e-9:
        return (0.0, 0.0, 0.0, 0.0)
    out_r = (fr * fa + br * ba * (1.0 - fa)) / out_a
    out_g = (fg_c * fa + bg_c * ba * (1.0 - fa)) / out_a
    out_b = (fb * fa + bb * ba * (1.0 - fa)) / out_a
    return (out_r, out_g, out_b, out_a)


def _srgb_channel_to_linear(channel_255: float) -> float:
    srgb = max(0.0, min(1.0, channel_255 / 255.0))
    if srgb <= 0.04045:
        return srgb / 12.92
    return ((srgb + 0.055) / 1.055) ** 2.4


def relative_luminance(rgb: Rgb) -> float:
    r, g, b = rgb
    return (
        0.2126 * _srgb_channel_to_linear(r)
        + 0.7152 * _srgb_channel_to_linear(g)
        + 0.0722 * _srgb_channel_to_linear(b)
    )


def contrast_ratio(fg_rgb: Rgb, bg_rgb: Rgb) -> float:
    l1 = relative_luminance(fg_rgb)
    l2 = relative_luminance(bg_rgb)
    lighter = max(l1, l2)
    darker = min(l1, l2)
    return (lighter + 0.05) / (darker + 0.05)


def rgba_to_hex(rgba: Rgba) -> str:
    r = max(0, min(255, int(round(rgba[0]))))
    g = max(0, min(255, int(round(rgba[1]))))
    b = max(0, min(255, int(round(rgba[2]))))
    return f"#{r:02x}{g:02x}{b:02x}"


_CONTRAST_PROBE_JS = """() => {
  const selectors = [
    'h1', 'h2', 'h3', 'p', 'a', 'button', 'th', 'td', 'label',
    '.stage-tag', '.backend-pill', '.latest-ticker', '.bh-stat-head span',
    '.bh-inv-name', '.bh-inv-qty', '.submit-summary', '.submit-status',
    '.card-tag', '.card-desc', '.card-meta', '.online-indicator',
    '[data-testid]'
  ].join(', ');

  function hasDirectText(el) {
    for (const node of el.childNodes) {
      if (node.nodeType === Node.TEXT_NODE && node.textContent.trim().length > 0) {
        return true;
      }
    }
    return false;
  }

  function isHiddenOrDisabled(el) {
    let cur = el;
    while (cur && cur.nodeType === Node.ELEMENT_NODE) {
      if (cur.hasAttribute('disabled') || cur.getAttribute('aria-hidden') === 'true') {
        return true;
      }
      const st = getComputedStyle(cur);
      if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) === 0) {
        return true;
      }
      cur = cur.parentElement;
    }
    return false;
  }

  const visibleCanvases = [];
  for (const c of document.querySelectorAll('canvas')) {
    if (isHiddenOrDisabled(c)) continue;
    const r = c.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) continue;
    visibleCanvases.push({
      el: c,
      left: r.left,
      right: r.right,
      top: r.top,
      bottom: r.bottom,
    });
  }

  const seen = new Set();
  const entries = [];
  for (const el of document.querySelectorAll(selectors)) {
    if (seen.has(el)) continue;
    seen.add(el);
    if (!hasDirectText(el)) continue;
    if (isHiddenOrDisabled(el)) continue;

    const rect = el.getBoundingClientRect();
    if (rect.width < 1 || rect.height < 1) continue;

    const style = getComputedStyle(el);
    const isCanvas = el.tagName.toLowerCase() === 'canvas';
    const overlappedCanvases = isCanvas
      ? []
      : visibleCanvases.filter(
          (c) =>
            c.el !== el &&
            rect.left < c.right &&
            rect.right > c.left &&
            rect.top < c.bottom &&
            rect.bottom > c.top
        );
    const overlapsCanvas = overlappedCanvases.length > 0;

    // Collect innermost-to-outermost layers; stop before the lowest common ancestor
    // shared with any overlapped <canvas> because that ancestor paints behind <canvas>.
    const layers = [];
    let cur = el;
    while (cur && cur.nodeType === Node.ELEMENT_NODE) {
      if (
        overlapsCanvas &&
        cur !== el &&
        overlappedCanvases.some((c) => cur.contains(c.el))
      ) {
        break;
      }
      const cst = getComputedStyle(cur);
      const parsedOpacity = parseFloat(cst.opacity || '1');
      layers.push({
        bg: cst.backgroundColor,
        opacity: Number.isFinite(parsedOpacity) ? parsedOpacity : 1.0,
      });
      cur = cur.parentElement;
    }

    const fontWeightRaw = style.fontWeight;
    const fontWeight = fontWeightRaw === 'bold' ? 700 : (parseInt(fontWeightRaw, 10) || 400);

    entries.push({
      tag: el.tagName.toLowerCase(),
      id: el.id || '',
      testid: el.getAttribute('data-testid') || '',
      className: typeof el.className === 'string' ? el.className : '',
      text: el.textContent.trim().slice(0, 48),
      color: style.color,
      fontSizePx: parseFloat(style.fontSize) || 14,
      fontWeight,
      layers,
      overlapsCanvas,
    });
  }
  return entries;
}"""


def audit_page_contrast(page: Page) -> dict[str, Any]:
    raw_entries: list[dict[str, Any]] = page.evaluate(_CONTRAST_PROBE_JS)
    failures: list[dict[str, Any]] = []
    samples: list[dict[str, Any]] = []
    min_ratio = float("inf")
    min_normal_ratio = float("inf")

    for entry in raw_entries:
        fg: Rgba = parse_css_color(entry["color"])
        bg: Rgba = (0.0, 0.0, 0.0, 0.0)

        # Fold CSS Compositing Level 1 isolated group opacity outward from target element
        # to outermost layer before compositing over the opaque backdrop.
        for layer in entry["layers"]:
            layer_bg = parse_css_color(layer["bg"])
            fg = alpha_composite(fg, layer_bg)
            bg = alpha_composite(bg, layer_bg)
            op = max(0.0, min(1.0, float(layer["opacity"])))
            fg = (fg[0], fg[1], fg[2], fg[3] * op)
            bg = (bg[0], bg[1], bg[2], bg[3] * op)

        if entry["overlapsCanvas"] and bg[3] < 0.999:
            backdrops: list[Rgba] = [
                (255.0, 255.0, 255.0, 1.0),
                (0.0, 0.0, 0.0, 1.0),
            ]
        else:
            backdrops = [(255.0, 255.0, 255.0, 1.0)]

        worst_ratio = float("inf")
        worst_fg = fg
        worst_bg = bg
        for backdrop in backdrops:
            resolved_fg = alpha_composite(fg, backdrop)
            resolved_bg = alpha_composite(bg, backdrop)
            ratio = contrast_ratio(resolved_fg[:3], resolved_bg[:3])
            if ratio < worst_ratio:
                worst_ratio = ratio
                worst_fg = resolved_fg
                worst_bg = resolved_bg

        font_size_px = float(entry["fontSizePx"])
        font_weight = int(entry["fontWeight"])
        is_large = font_size_px >= 24.0 or (font_weight >= 700 and font_size_px >= 18.66)
        required = 3.0 if is_large else 4.5

        min_ratio = min(min_ratio, worst_ratio)
        if not is_large:
            min_normal_ratio = min(min_normal_ratio, worst_ratio)

        record = {
            "element": entry["testid"] or entry["id"] or f"{entry['tag']}.{entry['className'].split()[0] if entry['className'] else ''}",
            "text": entry["text"],
            "fgSrgb": rgba_to_hex(worst_fg),
            "bgSrgb": rgba_to_hex(worst_bg),
            "contrastRatio": round(worst_ratio, 2),
            "requiredRatio": required,
            "fontSizePx": round(font_size_px, 2),
            "fontWeight": font_weight,
        }
        if len(samples) < 12:
            samples.append(record)
        if worst_ratio < required:
            failures.append(record)

    return {
        "standard": "WCAG 2.1",
        "colourSpace": "sRGB",
        "checkedCount": len(raw_entries),
        "minRatio": round(min_ratio, 2) if raw_entries else 0.0,
        "minNormalRatio": round(min_normal_ratio, 2) if min_normal_ratio < float("inf") else 0.0,
        "failureCount": len(failures),
        "failures": failures,
        "samples": samples,
    }


def record_design_rules_metrics(
    screenshots_dir: Path | None,
    section: str,
    payload: dict[str, Any],
) -> Path | None:
    if screenshots_dir is None:
        return None
    screenshots_dir.mkdir(parents=True, exist_ok=True)
    report_path = screenshots_dir / "design_rules_5_1_report.json"

    existing: dict[str, Any] = {}
    if report_path.is_file():
        try:
            existing = json.loads(report_path.read_text(encoding="utf-8"))
        except Exception:
            existing = {}

    existing.setdefault("standard", "design-rules §5.1 + WCAG 2.1")
    existing.setdefault("colourSpace", "sRGB")
    existing[section] = payload

    tmp_path = report_path.with_suffix(".json.tmp")
    tmp_path.write_text(
        json.dumps(existing, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    os.replace(tmp_path, report_path)
    return report_path
