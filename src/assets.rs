use std::collections::HashMap;
use std::fs;
use std::path::Path;

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;

const IMMUTABLE_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";
const REVALIDATE_CACHE_CONTROL: &str = "no-cache";

#[derive(Debug, Clone)]
pub struct PreparedAsset {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    pub etag: String,
    pub immutable_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StaticAssets {
    index: PreparedAsset,
    by_immutable_path: HashMap<String, PreparedAsset>,
    by_legacy_path: HashMap<String, PreparedAsset>,
}

impl StaticAssets {
    /// Loads and fingerprints the static frontend DAG in topological order:
    /// leaf assets (CSS/JS modules) -> `game.js` -> `index.html`.
    pub fn load(public_dir: &Path) -> Result<Self, std::io::Error> {
        let styles = load_leaf(public_dir, "styles.css", "text/css; charset=utf-8")?;
        let audio = load_leaf(public_dir, "audio.js", "text/javascript; charset=utf-8")?;
        let renderer = load_leaf(public_dir, "renderer.js", "text/javascript; charset=utf-8")?;
        let scoring = load_leaf(public_dir, "scoring.js", "text/javascript; charset=utf-8")?;

        let raw_game = fs::read_to_string(public_dir.join("game.js"))?;
        let rewritten_game = raw_game
            .replace("'/audio.js'", &format!("'{}'", audio.immutable_path()))
            .replace("'/renderer.js'", &format!("'{}'", renderer.immutable_path()))
            .replace("'/scoring.js'", &format!("'{}'", scoring.immutable_path()));
        let game = build_fingerprinted_asset(
            "game",
            "js",
            rewritten_game.into_bytes(),
            "text/javascript; charset=utf-8",
        );

        let raw_index = fs::read_to_string(public_dir.join("index.html"))?;
        let rewritten_index = raw_index
            .replace(
                "href=\"/styles.css\"",
                &format!("href=\"{}\"", styles.immutable_path()),
            )
            .replace(
                "src=\"/game.js\"",
                &format!("src=\"{}\"", game.immutable_path()),
            );
        let index_bytes = rewritten_index.into_bytes();
        let index_etag = format!("\"{}\"", fnv1a_hex(&index_bytes));
        let index = PreparedAsset {
            bytes: index_bytes,
            content_type: "text/html; charset=utf-8",
            etag: index_etag,
            immutable_path: None,
        };

        let entries = [
            ("/styles.css", styles),
            ("/audio.js", audio),
            ("/renderer.js", renderer),
            ("/scoring.js", scoring),
            ("/game.js", game),
        ];

        let mut by_immutable_path = HashMap::with_capacity(entries.len());
        let mut by_legacy_path = HashMap::with_capacity(entries.len());
        for (legacy_path, asset) in entries {
            if let Some(immutable_path) = asset.immutable_path.clone() {
                by_immutable_path.insert(immutable_path, asset.clone());
            }
            by_legacy_path.insert(legacy_path.to_owned(), asset);
        }

        Ok(Self {
            index,
            by_immutable_path,
            by_legacy_path,
        })
    }

    pub fn serve_index(&self, req_headers: &HeaderMap) -> Response {
        build_response(&self.index, req_headers, REVALIDATE_CACHE_CONTROL)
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

fn load_leaf(
    public_dir: &Path,
    filename: &str,
    content_type: &'static str,
) -> Result<PreparedAsset, std::io::Error> {
    let bytes = fs::read(public_dir.join(filename))?;
    let (stem, ext) = filename.rsplit_once('.').unwrap_or((filename, ""));
    Ok(build_fingerprinted_asset(stem, ext, bytes, content_type))
}

fn build_fingerprinted_asset(
    stem: &str,
    ext: &str,
    bytes: Vec<u8>,
    content_type: &'static str,
) -> PreparedAsset {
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

    fn write_fixture(dir: &Path, css: &str, renderer: &str) {
        fs::write(
            dir.join("index.html"),
            r#"<link rel="stylesheet" href="/styles.css" /><script type="module" src="/game.js"></script>"#,
        )
        .expect("write index");
        fs::write(dir.join("styles.css"), css).expect("write css");
        fs::write(dir.join("audio.js"), "export const a = 1;").expect("write audio");
        fs::write(dir.join("renderer.js"), renderer).expect("write renderer");
        fs::write(dir.join("scoring.js"), "export const s = 1;").expect("write scoring");
        fs::write(
            dir.join("game.js"),
            "import '/audio.js';\nimport '/renderer.js';\nimport '/scoring.js';\n",
        )
        .expect("write game");
    }

    #[test]
    fn leaf_hash_propagation_only_invalidates_dependent_assets() {
        let base = std::env::temp_dir().join(format!("patrick-assets-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create temp dir");

        write_fixture(&base, "body { color: #111; }", "export const r = 1;");
        let v1 = StaticAssets::load(&base).expect("load v1");

        // Changing only styles.css changes styles + index, leaving game/renderer/audio/scoring untouched.
        write_fixture(&base, "body { color: #222; }", "export const r = 1;");
        let v2 = StaticAssets::load(&base).expect("load v2");
        assert_ne!(
            v1.by_legacy_path["/styles.css"].immutable_path,
            v2.by_legacy_path["/styles.css"].immutable_path
        );
        assert_eq!(
            v1.by_legacy_path["/game.js"].immutable_path,
            v2.by_legacy_path["/game.js"].immutable_path
        );
        assert_ne!(v1.index.etag, v2.index.etag);

        // Changing renderer.js propagates to game.js + index.html, while styles/audio/scoring stay unchanged.
        write_fixture(&base, "body { color: #222; }", "export const r = 2;");
        let v3 = StaticAssets::load(&base).expect("load v3");
        assert_eq!(
            v2.by_legacy_path["/styles.css"].immutable_path,
            v3.by_legacy_path["/styles.css"].immutable_path
        );
        assert_eq!(
            v2.by_legacy_path["/audio.js"].immutable_path,
            v3.by_legacy_path["/audio.js"].immutable_path
        );
        assert_ne!(
            v2.by_legacy_path["/renderer.js"].immutable_path,
            v3.by_legacy_path["/renderer.js"].immutable_path
        );
        assert_ne!(
            v2.by_legacy_path["/game.js"].immutable_path,
            v3.by_legacy_path["/game.js"].immutable_path
        );
        assert_ne!(v2.index.etag, v3.index.etag);

        let _ = fs::remove_dir_all(&base);
    }
}
