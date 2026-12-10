use std::collections::HashMap;
use std::fs;
use std::path::Path;

use axum::body::{Body, Bytes};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;

const IMMUTABLE_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";
const REVALIDATE_CACHE_CONTROL: &str = "no-cache";

#[derive(Debug, Clone)]
pub struct PreparedAsset {
    pub bytes: Bytes,
    pub content_type: &'static str,
    pub etag: String,
    pub immutable_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StaticAssets {
    pages: HashMap<String, PreparedAsset>,
    by_immutable_path: HashMap<String, PreparedAsset>,
    by_legacy_path: HashMap<String, PreparedAsset>,
}

impl StaticAssets {
    /// Loads and fingerprints the monorepo frontend DAG in topological order:
    /// shared assets -> per-game leaf JS/WASM -> dependent scripts -> HTML pages.
    pub fn load(web_root: &Path) -> Result<Self, std::io::Error> {
        let shared_dir = web_root.join("packages/web-shared");
        let hub_dir = web_root.join("apps/hub");
        let sarang_dir = web_root.join("games/saranghaeyo/web");
        let maze_dir = web_root.join("games/maze/web");
        let bh_dir = web_root.join("games/blockheads/web");

        let styles = load_leaf(&shared_dir.join("styles.css"), "styles", "css", "text/css; charset=utf-8")?;
        let archive_js = load_leaf(&shared_dir.join("archive.js"), "archive", "js", "text/javascript; charset=utf-8")?;

        let hub_js = load_script_with_replacements(
            &hub_dir.join("hub.js"),
            "hub",
            &[("'/shared/archive.js'", &format!("'{}'", archive_js.immutable_path()))],
        )?;

        let audio = load_leaf(&sarang_dir.join("audio.js"), "saranghaeyo-audio", "js", "text/javascript; charset=utf-8")?;
        let renderer = load_leaf(&sarang_dir.join("renderer.js"), "saranghaeyo-renderer", "js", "text/javascript; charset=utf-8")?;
        let scoring = load_leaf(&sarang_dir.join("scoring.js"), "saranghaeyo-scoring", "js", "text/javascript; charset=utf-8")?;
        let game_js = load_script_with_replacements(
            &sarang_dir.join("game.js"),
            "saranghaeyo-game",
            &[
                ("'/audio.js'", &format!("'{}'", audio.immutable_path())),
                ("'/renderer.js'", &format!("'{}'", renderer.immutable_path())),
                ("'/scoring.js'", &format!("'{}'", scoring.immutable_path())),
            ],
        )?;

        let maze_js = load_script_with_replacements(
            &maze_dir.join("maze.js"),
            "maze",
            &[("'/shared/archive.js'", &format!("'{}'", archive_js.immutable_path()))],
        )?;

        let bh_locale = load_leaf(
            &bh_dir.join("locale_ko.js"),
            "blockheads-locale-ko",
            "js",
            "text/javascript; charset=utf-8",
        )?;
        let bh_storage = load_leaf(
            &bh_dir.join("storage.js"),
            "blockheads-storage",
            "js",
            "text/javascript; charset=utf-8",
        )?;
        let bh_minimap = load_leaf(
            &bh_dir.join("minimap.js"),
            "blockheads-minimap",
            "js",
            "text/javascript; charset=utf-8",
        )?;
        let bh_audio = load_leaf(
            &bh_dir.join("audio.js"),
            "blockheads-audio",
            "js",
            "text/javascript; charset=utf-8",
        )?;

        let archive_ref = format!("'{}'", archive_js.immutable_path());
        let locale_ref = format!("'{}'", bh_locale.immutable_path());
        let storage_ref = format!("'{}'", bh_storage.immutable_path());
        let minimap_ref = format!("'{}'", bh_minimap.immutable_path());
        let audio_ref = format!("'{}'", bh_audio.immutable_path());

        let bh_pkg_dir = bh_dir.join("pkg");
        let wasm_bin_path = bh_pkg_dir.join("game_blockheads_wasm_bg.wasm");
        let wasm_glue_path = bh_pkg_dir.join("game_blockheads_wasm.js");

        let mut extra_entries: Vec<(&str, PreparedAsset)> = Vec::new();
        let bh_js = if wasm_bin_path.exists() && wasm_glue_path.exists() {
            let wasm_bin = load_leaf(
                &wasm_bin_path,
                "blockheads-wasm-bg",
                "wasm",
                "application/wasm",
            )?;
            let wasm_glue = load_script_with_replacements(
                &wasm_glue_path,
                "blockheads-wasm",
                &[(
                    "'game_blockheads_wasm_bg.wasm'",
                    &format!("'{}'", wasm_bin.immutable_path()),
                )],
            )?;
            let wasm_glue_ref = format!("'{}'", wasm_glue.immutable_path());
            let shell = load_script_with_replacements(
                &bh_dir.join("blockheads.js"),
                "blockheads",
                &[
                    ("'/shared/archive.js'", &archive_ref),
                    ("'/games/blockheads/locale_ko.js'", &locale_ref),
                    ("'/games/blockheads/storage.js'", &storage_ref),
                    ("'/games/blockheads/minimap.js'", &minimap_ref),
                    ("'/games/blockheads/audio.js'", &audio_ref),
                    ("'/games/blockheads/pkg/game_blockheads_wasm.js'", &wasm_glue_ref),
                ],
            )?;
            extra_entries.push(("/games/blockheads/pkg/game_blockheads_wasm_bg.wasm", wasm_bin));
            extra_entries.push(("/games/blockheads/pkg/game_blockheads_wasm.js", wasm_glue));
            shell
        } else {
            load_script_with_replacements(
                &bh_dir.join("blockheads.js"),
                "blockheads",
                &[
                    ("'/shared/archive.js'", &archive_ref),
                    ("'/games/blockheads/locale_ko.js'", &locale_ref),
                    ("'/games/blockheads/storage.js'", &storage_ref),
                    ("'/games/blockheads/minimap.js'", &minimap_ref),
                    ("'/games/blockheads/audio.js'", &audio_ref),
                ],
            )?
        };

        let mut pages = HashMap::with_capacity(4);
        pages.insert(
            "hub".to_owned(),
            load_html_page(&hub_dir.join("index.html"), &styles, "/hub/hub.js", &hub_js)?,
        );
        pages.insert(
            "saranghaeyo".to_owned(),
            load_html_page(
                &sarang_dir.join("index.html"),
                &styles,
                "/games/saranghaeyo/game.js",
                &game_js,
            )?,
        );
        pages.insert(
            "maze".to_owned(),
            load_html_page(
                &maze_dir.join("index.html"),
                &styles,
                "/games/maze/maze.js",
                &maze_js,
            )?,
        );
        pages.insert(
            "blockheads".to_owned(),
            load_html_page(
                &bh_dir.join("index.html"),
                &styles,
                "/games/blockheads/blockheads.js",
                &bh_js,
            )?,
        );

        let mut entries: Vec<(&str, PreparedAsset)> = vec![
            ("/shared/styles.css", styles),
            ("/shared/archive.js", archive_js),
            ("/hub/hub.js", hub_js),
            ("/games/saranghaeyo/audio.js", audio),
            ("/games/saranghaeyo/renderer.js", renderer),
            ("/games/saranghaeyo/scoring.js", scoring),
            ("/games/saranghaeyo/game.js", game_js),
            ("/games/maze/maze.js", maze_js),
            ("/games/blockheads/locale_ko.js", bh_locale),
            ("/games/blockheads/storage.js", bh_storage),
            ("/games/blockheads/minimap.js", bh_minimap),
            ("/games/blockheads/audio.js", bh_audio),
            ("/games/blockheads/blockheads.js", bh_js),
        ];
        entries.extend(extra_entries);

        let mut by_immutable_path = HashMap::with_capacity(entries.len());
        let mut by_legacy_path = HashMap::with_capacity(entries.len());
        for (legacy_path, asset) in entries {
            if let Some(immutable_path) = asset.immutable_path.clone() {
                by_immutable_path.insert(immutable_path, asset.clone());
            }
            by_legacy_path.insert(legacy_path.to_owned(), asset);
        }

        Ok(Self {
            pages,
            by_immutable_path,
            by_legacy_path,
        })
    }

    pub fn serve_page(&self, key: &str, req_headers: &HeaderMap) -> Option<Response> {
        let page = self.pages.get(key)?;
        Some(build_response(page, req_headers, REVALIDATE_CACHE_CONTROL))
    }

    pub fn serve_fingerprinted(&self, path: &str, req_headers: &HeaderMap) -> Option<Response> {
        let asset = self.by_immutable_path.get(path)?;
        Some(build_response(asset, req_headers, IMMUTABLE_CACHE_CONTROL))
    }

    pub fn serve_legacy(&self, path: &str, req_headers: &HeaderMap) -> Option<Response> {
        let asset = self.by_legacy_path.get(path)?;
        Some(build_response(asset, req_headers, REVALIDATE_CACHE_CONTROL))
    }
}

impl PreparedAsset {
    fn immutable_path(&self) -> &str {
        self.immutable_path.as_deref().unwrap_or("")
    }
}

fn load_html_page(
    path: &Path,
    styles: &PreparedAsset,
    script_src: &str,
    script_asset: &PreparedAsset,
) -> Result<PreparedAsset, std::io::Error> {
    let raw_html = fs::read_to_string(path)?;
    let rewritten = raw_html
        .replace(
            "href=\"/shared/styles.css\"",
            &format!("href=\"{}\"", styles.immutable_path()),
        )
        .replace(
            &format!("src=\"{script_src}\""),
            &format!("src=\"{}\"", script_asset.immutable_path()),
        );
    let bytes = Bytes::from(rewritten.into_bytes());
    let etag = format!("\"{}\"", fnv1a_hex(&bytes));
    Ok(PreparedAsset {
        bytes,
        content_type: "text/html; charset=utf-8",
        etag,
        immutable_path: None,
    })
}

fn load_script_with_replacements(
    path: &Path,
    stem: &str,
    replacements: &[(&str, &str)],
) -> Result<PreparedAsset, std::io::Error> {
    let mut content = fs::read_to_string(path)?;
    for &(from, to) in replacements {
        content = content.replace(from, to);
    }
    Ok(build_fingerprinted_asset(
        stem,
        "js",
        content.into_bytes(),
        "text/javascript; charset=utf-8",
    ))
}

fn load_leaf(
    path: &Path,
    stem: &str,
    ext: &str,
    content_type: &'static str,
) -> Result<PreparedAsset, std::io::Error> {
    let bytes = fs::read(path)?;
    Ok(build_fingerprinted_asset(stem, ext, bytes, content_type))
}

fn build_fingerprinted_asset(
    stem: &str,
    ext: &str,
    bytes: Vec<u8>,
    content_type: &'static str,
) -> PreparedAsset {
    let bytes = Bytes::from(bytes);
    let hash = fnv1a_hex(&bytes);
    let etag = format!("\"{hash}\"");
    let immutable_path = format!("/assets/{stem}.{hash}.{ext}");
    PreparedAsset {
        bytes,
        content_type,
        etag,
        immutable_path: Some(immutable_path),
    }
}

fn build_response(
    asset: &PreparedAsset,
    req_headers: &HeaderMap,
    cache_control: &'static str,
) -> Response {
    if etag_matches(req_headers, &asset.etag) {
        let mut resp = Response::new(Body::empty());
        *resp.status_mut() = StatusCode::NOT_MODIFIED;
        let headers = resp.headers_mut();
        headers.insert(CACHE_CONTROL, HeaderValue::from_static(cache_control));
        if let Ok(etag_val) = HeaderValue::from_str(&asset.etag) {
            headers.insert(ETAG, etag_val);
        }
        return resp;
    }

    let mut resp = Response::new(Body::from(asset.bytes.clone()));
    let headers = resp.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(asset.content_type));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static(cache_control));
    if let Ok(etag_val) = HeaderValue::from_str(&asset.etag) {
        headers.insert(ETAG, etag_val);
    }
    resp
}

fn etag_matches(req_headers: &HeaderMap, etag: &str) -> bool {
    let Some(raw) = req_headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };

    raw.split(',')
        .map(str::trim)
        .any(|candidate| candidate == "*" || candidate == etag || candidate.strip_prefix("W/") == Some(etag))
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x00000100000001b3);
    }
    format!("{hash:016x}")[..12].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_fixture(
        root: &Path,
        css: &str,
        renderer: &str,
        locale_ko: &str,
        wasm_bytes: &[u8],
    ) {
        for rel in [
            "packages/web-shared",
            "apps/hub",
            "games/saranghaeyo/web",
            "games/maze/web",
            "games/blockheads/web/pkg",
        ] {
            fs::create_dir_all(root.join(rel)).expect("mkdir");
        }
        fs::write(root.join("packages/web-shared/styles.css"), css).expect("css");
        fs::write(root.join("packages/web-shared/archive.js"), "export const x = 1;").expect("archive");
        fs::write(
            root.join("apps/hub/index.html"),
            r#"<link rel="stylesheet" href="/shared/styles.css" /><script type="module" src="/hub/hub.js"></script>"#,
        )
        .expect("hub html");
        fs::write(root.join("apps/hub/hub.js"), "import '/shared/archive.js';").expect("hub js");
        fs::write(
            root.join("games/saranghaeyo/web/index.html"),
            r#"<link rel="stylesheet" href="/shared/styles.css" /><script type="module" src="/games/saranghaeyo/game.js"></script>"#,
        )
        .expect("sarang html");
        fs::write(root.join("games/saranghaeyo/web/audio.js"), "export const a = 1;").expect("audio");
        fs::write(root.join("games/saranghaeyo/web/renderer.js"), renderer).expect("renderer");
        fs::write(root.join("games/saranghaeyo/web/scoring.js"), "export const s = 1;").expect("scoring");
        fs::write(
            root.join("games/saranghaeyo/web/game.js"),
            "import '/audio.js';\nimport '/renderer.js';\nimport '/scoring.js';\n",
        )
        .expect("game js");
        fs::write(
            root.join("games/maze/web/index.html"),
            r#"<link rel="stylesheet" href="/shared/styles.css" /><script type="module" src="/games/maze/maze.js"></script>"#,
        )
        .expect("maze html");
        fs::write(root.join("games/maze/web/maze.js"), "import '/shared/archive.js';").expect("maze js");
        fs::write(
            root.join("games/blockheads/web/index.html"),
            r#"<link rel="stylesheet" href="/shared/styles.css" /><script type="module" src="/games/blockheads/blockheads.js"></script>"#,
        )
        .expect("bh html");
        fs::write(root.join("games/blockheads/web/locale_ko.js"), locale_ko).expect("bh locale");
        fs::write(root.join("games/blockheads/web/storage.js"), "export const st = 1;").expect("bh storage");
        fs::write(root.join("games/blockheads/web/minimap.js"), "export const mm = 1;").expect("bh minimap");
        fs::write(root.join("games/blockheads/web/audio.js"), "export const au = 1;").expect("bh audio");
        fs::write(
            root.join("games/blockheads/web/blockheads.js"),
            "import '/shared/archive.js';\nimport '/games/blockheads/locale_ko.js';\nimport '/games/blockheads/storage.js';\nimport '/games/blockheads/minimap.js';\nimport '/games/blockheads/audio.js';\nimport init from '/games/blockheads/pkg/game_blockheads_wasm.js';",
        )
        .expect("bh js");
        fs::write(
            root.join("games/blockheads/web/pkg/game_blockheads_wasm.js"),
            "const url = new URL('game_blockheads_wasm_bg.wasm', import.meta.url);",
        )
        .expect("wasm glue");
        fs::write(
            root.join("games/blockheads/web/pkg/game_blockheads_wasm_bg.wasm"),
            wasm_bytes,
        )
        .expect("wasm bin");
    }

    #[test]
    fn wasm_and_per_game_hashes_propagate_only_along_dag() {
        let base = std::env::temp_dir().join(format!("monorepo-assets-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);

        write_fixture(
            &base,
            "body { color: #111; }",
            "export const r = 1;",
            "export const L = 'v1';",
            b"\0asm1",
        );
        let v1 = StaticAssets::load(&base).expect("v1");

        // Changing only the WASM binary invalidates wasm_bg -> wasm_glue -> blockheads.js -> blockheads page,
        // leaving hub, saranghaeyo, and maze completely untouched.
        write_fixture(
            &base,
            "body { color: #111; }",
            "export const r = 1;",
            "export const L = 'v1';",
            b"\0asm2",
        );
        let v2 = StaticAssets::load(&base).expect("v2");
        assert_ne!(v1.pages["blockheads"].etag, v2.pages["blockheads"].etag);
        assert_eq!(v1.pages["hub"].etag, v2.pages["hub"].etag);
        assert_eq!(v1.pages["saranghaeyo"].etag, v2.pages["saranghaeyo"].etag);
        assert_eq!(v1.pages["maze"].etag, v2.pages["maze"].etag);

        // Changing only locale_ko.js propagates to blockheads.js and blockheads page only.
        write_fixture(
            &base,
            "body { color: #111; }",
            "export const r = 1;",
            "export const L = 'v2';",
            b"\0asm2",
        );
        let v3 = StaticAssets::load(&base).expect("v3");
        assert_ne!(v2.pages["blockheads"].etag, v3.pages["blockheads"].etag);
        assert_eq!(v2.pages["hub"].etag, v3.pages["hub"].etag);
        assert_eq!(v2.pages["saranghaeyo"].etag, v3.pages["saranghaeyo"].etag);
        assert_eq!(v2.pages["maze"].etag, v3.pages["maze"].etag);

        let bh_js_text = std::str::from_utf8(&v3.by_legacy_path["/games/blockheads/blockheads.js"].bytes)
            .expect("utf8 bh js");
        assert!(bh_js_text.contains("/assets/blockheads-locale-ko."));
        assert!(bh_js_text.contains("/assets/blockheads-storage."));
        assert!(bh_js_text.contains("/assets/blockheads-minimap."));
        assert!(bh_js_text.contains("/assets/blockheads-audio."));

        let _ = fs::remove_dir_all(&base);
    }
}
