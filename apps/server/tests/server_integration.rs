use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;

use archive_server::db::{DbLocation, RankingRepository};
use archive_server::http::{AppConfig, AppState, build_router};

fn test_web_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn perfect_tour_json(sold_indices: &[usize]) -> Value {
    let stages = [
        "sub_normal",
        "moai_artist",
        "pine_choco",
        "shell_nap",
        "anchor_gym",
        "ship_spooky",
    ];
    let rounds: Vec<Value> = stages
        .iter()
        .enumerate()
        .map(|(i, stage)| {
            json!({
                "stageId": stage,
                "notes": ["perfect", "perfect", "perfect", "perfect"],
                "soldChocolate": sold_indices.contains(&i),
            })
        })
        .collect();
    Value::Array(rounds)
}

async fn send_json(
    app: &axum::Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let req_body = if let Some(payload) = body {
        builder = builder.header("content-type", "application/json");
        Body::from(payload.to_string())
    } else {
        Body::empty()
    };

    let response = app
        .clone()
        .oneshot(builder.body(req_body).expect("valid request"))
        .await
        .expect("router response");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body bytes")
        .to_bytes();
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

#[tokio::test]
async fn saranghaeyo_scoring_and_phase6_filters_remain_intact() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let config = AppConfig::with_web_root(test_web_root());
    let state = AppState::new(repo, config.score_rate_limit, config.event_rate_limit);
    let app = build_router(state, &config);

    let (status, health) = send_json(&app, Method::GET, "/api/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["ok"], true);

    let (status, p1) = send_json(
        &app,
        Method::POST,
        "/api/scores",
        Some(json!({
            "nickname": "뚱이1호",
            "score": 999999,
            "rounds": perfect_tour_json(&[2]),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(p1["entry"]["score"], 4350);
    assert_eq!(p1["entry"]["grade"], "S");

    let (status, p2) = send_json(
        &app,
        Method::POST,
        "/api/scores",
        Some(json!({
            "nickname": "초코부자",
            "rounds": [
                { "stageId": "krusty_krab", "notes": ["perfect", "perfect", "perfect", "perfect"], "soldChocolate": true },
                { "stageId": "sandys_dome", "notes": ["perfect", "perfect", "perfect", "perfect"], "soldChocolate": true },
                { "stageId": "chum_bucket", "notes": ["perfect", "perfect", "perfect", "perfect"], "soldChocolate": true },
                { "stageId": "sub_normal", "notes": ["good", "good", "good", "good"], "soldChocolate": true },
                { "stageId": "moai_artist", "notes": ["off", "off", "off", "off"], "soldChocolate": true },
                { "stageId": "ship_spooky", "notes": ["miss", "miss", "miss", "miss"], "soldChocolate": true },
            ],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(p2["entry"]["chocolatesSold"], 3);

    let (status, by_choco) = send_json(
        &app,
        Method::GET,
        "/api/leaderboard?limit=10&period=daily&category=chocolates",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_choco["leaderboard"][0]["nickname"], "초코부자");
}

#[tokio::test]
async fn arcade_maze_blockheads_and_hub_summary_apis_enforce_server_scoring() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let config = AppConfig::with_web_root(test_web_root());
    let state = AppState::new(repo, config.score_rate_limit, config.event_rate_limit);
    let app = build_router(state, &config);

    // 1. Valid Maze run
    let (status, maze_res) = send_json(
        &app,
        Method::POST,
        "/api/arcade/maze/scores",
        Some(json!({
            "nickname": "미로왕",
            "stage": 2,
            "dots": 180,
            "pellets": 4,
            "ghosts": 5,
            "fruits": 1,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(maze_res["entry"]["score"], 1800 + 200 + 2000 + 300 + 500);
    assert_eq!(maze_res["entry"]["rank"], 1);

    // 2. Spoofed Maze run rejected
    let (bad_maze, _) = send_json(
        &app,
        Method::POST,
        "/api/arcade/maze/scores",
        Some(json!({
            "nickname": "해커",
            "stage": 1,
            "dots": 10,
            "pellets": 1,
            "ghosts": 99,
            "fruits": 0,
        })),
    )
    .await;
    assert_eq!(bad_maze, StatusCode::BAD_REQUEST);

    // 3. Valid Blockheads run
    let (status, bh_res) = send_json(
        &app,
        Method::POST,
        "/api/arcade/blockheads/scores",
        Some(json!({
            "nickname": "동굴광부",
            "daysSurvived": 5,
            "blocksMined": 200,
            "oresSmelted": 6,
            "itemsCrafted": 12,
            "deepestDepth": 30,
            "mobsDefeated": 2,
            "benchTier": 3,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(bh_res["entry"]["score"], 1250 + 400 + 240 + 420 + 450 + 240 + 900);

    // 4. Hub summary reflects all 3 games
    let (status, hub) = send_json(&app, Method::GET, "/api/hub/summary", None).await;
    assert_eq!(status, StatusCode::OK);
    let games = hub["games"].as_array().expect("games array");
    assert_eq!(games.len(), 3);
    let maze_meta = games.iter().find(|g| g["gameId"] == "maze").expect("maze");
    assert_eq!(maze_meta["topNickname"], "미로왕");
    let bh_meta = games.iter().find(|g| g["gameId"] == "blockheads").expect("blockheads");
    assert_eq!(bh_meta["topNickname"], "동굴광부");
}

#[tokio::test]
async fn monorepo_pages_fingerprint_assets_and_serve_immutable_wasm() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let config = AppConfig::with_web_root(test_web_root());
    let state = AppState::new(repo, config.score_rate_limit, config.event_rate_limit);
    let app = build_router(state, &config);

    for page_path in ["/", "/saranghaeyo", "/maze", "/blockheads"] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(page_path).body(Body::empty()).expect("req"))
            .await
            .expect("page resp");
        assert_eq!(resp.status(), StatusCode::OK, "expected 200 for {page_path}");
        assert_eq!(
            resp.headers().get("cache-control").and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );
        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .expect("etag")
            .to_owned();

        // Conditional GET returns 304
        let cond = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(page_path)
                    .header("if-none-match", &etag)
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("cond resp");
        assert_eq!(cond.status(), StatusCode::NOT_MODIFIED);

        let html = String::from_utf8(
            resp.into_body().collect().await.expect("body").to_bytes().to_vec(),
        )
        .expect("utf8 html");
        assert!(html.contains("/assets/styles."), "expected fingerprinted styles on {page_path}");
    }

    // Verify Blockheads page links fingerprinted JS -> WASM glue -> immutable application/wasm binary
    let bh_html = String::from_utf8(
        app.clone()
            .oneshot(Request::builder().uri("/blockheads").body(Body::empty()).expect("req"))
            .await
            .expect("bh page")
            .into_body()
            .collect()
            .await
            .expect("bytes")
            .to_bytes()
            .to_vec(),
    )
    .expect("utf8");
    let bh_js_src = bh_html
        .split("src=\"")
        .skip(1)
        .filter_map(|p| p.split('"').next())
        .find(|s| s.starts_with("/assets/blockheads.") && s.ends_with(".js"))
        .expect("fingerprinted blockheads.js");
    let bh_js_resp = app
        .clone()
        .oneshot(Request::builder().uri(bh_js_src).body(Body::empty()).expect("req"))
        .await
        .expect("bh js");
    assert_eq!(
        bh_js_resp.headers().get("cache-control").and_then(|v| v.to_str().ok()),
        Some("public, max-age=31536000, immutable")
    );
    let bh_js_body = String::from_utf8(
        bh_js_resp.into_body().collect().await.expect("bytes").to_bytes().to_vec(),
    )
    .expect("utf8");
    let wasm_glue_src = bh_js_body
        .split('\'')
        .find(|s| s.starts_with("/assets/blockheads-wasm.") && s.ends_with(".js"))
        .expect("fingerprinted wasm glue");
    let wasm_glue_body = String::from_utf8(
        app.clone()
            .oneshot(Request::builder().uri(wasm_glue_src).body(Body::empty()).expect("req"))
            .await
            .expect("glue")
            .into_body()
            .collect()
            .await
            .expect("bytes")
            .to_bytes()
            .to_vec(),
    )
    .expect("utf8");
    let wasm_bin_src = wasm_glue_body
        .split('\'')
        .find(|s| s.starts_with("/assets/blockheads-wasm-bg.") && s.ends_with(".wasm"))
        .expect("fingerprinted wasm binary");
    let wasm_resp = app
        .clone()
        .oneshot(Request::builder().uri(wasm_bin_src).body(Body::empty()).expect("req"))
        .await
        .expect("wasm resp");
    assert_eq!(wasm_resp.status(), StatusCode::OK);
    assert_eq!(
        wasm_resp.headers().get("content-type").and_then(|v| v.to_str().ok()),
        Some("application/wasm")
    );
    assert_eq!(
        wasm_resp.headers().get("cache-control").and_then(|v| v.to_str().ok()),
        Some("public, max-age=31536000, immutable")
    );
}

#[tokio::test]
async fn sse_stream_pushes_live_events_and_cleans_up_presence() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let config = AppConfig::with_web_root(test_web_root());
    let state = AppState::new(repo, config.score_rate_limit, config.event_rate_limit);
    let hub = state.hub.clone();
    let app = build_router(state, &config);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");

    let server_task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });

    let mut stream = TcpStream::connect(addr).await.expect("connect sse");
    stream
        .write_all(b"GET /api/stream HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\n\r\n")
        .await
        .expect("write request");

    let mut buf = vec![0_u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf))
        .await
        .expect("sse init timeout")
        .expect("read init");
    let first_chunk = String::from_utf8_lossy(&buf[..n]).to_string();
    assert!(first_chunk.contains("event: init"));
    assert_eq!(hub.online_count(), 1);

    drop(stream);
    for _ in 0..30 {
        if hub.online_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(hub.online_count(), 0);
    server_task.abort();
}

#[tokio::test]
async fn blockheads_v16_asset_dag_compression_scoring_bounds_and_rate_limit() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let mut config = AppConfig::with_web_root(test_web_root());
    config.score_rate_limit = 3;
    let state = AppState::new(repo, config.score_rate_limit, config.event_rate_limit);
    let app = build_router(state, &config);

    // 1. Legacy and fingerprinted v1.6.x Blockheads JS routes
    for legacy_path in [
        "/games/blockheads/locale_ko.js",
        "/games/blockheads/storage.js",
        "/games/blockheads/minimap.js",
        "/games/blockheads/audio.js",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(legacy_path)
                    .header("accept-encoding", "br, gzip")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("legacy resp");
        assert_eq!(resp.status(), StatusCode::OK, "expected 200 for {legacy_path}");
        assert_eq!(
            resp.headers().get("content-type").and_then(|v| v.to_str().ok()),
            Some("text/javascript; charset=utf-8")
        );
        let encoding = resp
            .headers()
            .get("content-encoding")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            encoding == "br" || encoding == "gzip",
            "expected br or gzip for {legacy_path}, got {encoding}"
        );
    }

    let bh_js_body = String::from_utf8(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/games/blockheads/blockheads.js")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("bh js")
            .into_body()
            .collect()
            .await
            .expect("bytes")
            .to_bytes()
            .to_vec(),
    )
    .expect("utf8");

    for prefix in [
        "/assets/blockheads-locale-ko.",
        "/assets/blockheads-storage.",
        "/assets/blockheads-minimap.",
        "/assets/blockheads-audio.",
    ] {
        let asset_url = bh_js_body
            .split('\'')
            .find(|s| s.starts_with(prefix) && s.ends_with(".js"))
            .unwrap_or_else(|| panic!("missing fingerprinted import for {prefix}"));
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(asset_url).body(Body::empty()).expect("req"))
            .await
            .expect("fingerprinted resp");
        assert_eq!(resp.status(), StatusCode::OK, "failed {asset_url}");
        assert_eq!(
            resp.headers().get("cache-control").and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .expect("etag")
            .to_owned();
        let cond = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(asset_url)
                    .header("if-none-match", &etag)
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("cond resp");
        assert_eq!(cond.status(), StatusCode::NOT_MODIFIED);
    }

    // 2. Custom rules runs are rejected with 400
    let (custom_status, custom_body) = send_json(
        &app,
        Method::POST,
        "/api/arcade/blockheads/scores",
        Some(json!({
            "nickname": "자유모드",
            "daysSurvived": 5,
            "blocksMined": 40,
            "oresSmelted": 4,
            "itemsCrafted": 6,
            "deepestDepth": 18,
            "mobsDefeated": 1,
            "benchTier": 2,
            "customRulesEnabled": true,
        })),
    )
    .await;
    assert_eq!(custom_status, StatusCode::BAD_REQUEST);
    assert!(
        custom_body["error"]
            .as_str()
            .unwrap_or("")
            .contains("custom rules")
    );

    // 3. Valid v1.6.x upper bounds accepted; out-of-bounds rejected
    let (max_ok_status, _) = send_json(
        &app,
        Method::POST,
        "/api/arcade/blockheads/scores",
        Some(json!({
            "nickname": "심해탐험",
            "daysSurvived": 20,
            "blocksMined": 1000,
            "oresSmelted": 60,
            "itemsCrafted": 80,
            "deepestDepth": 256,
            "mobsDefeated": 12,
            "benchTier": 10,
            "customRulesEnabled": false,
        })),
    )
    .await;
    assert_eq!(max_ok_status, StatusCode::CREATED);

    let (oob_status, _) = send_json(
        &app,
        Method::POST,
        "/api/arcade/blockheads/scores",
        Some(json!({
            "nickname": "범위초과",
            "daysSurvived": 5,
            "blocksMined": 10,
            "oresSmelted": 0,
            "itemsCrafted": 0,
            "deepestDepth": 257,
            "mobsDefeated": 0,
            "benchTier": 11,
            "customRulesEnabled": false,
        })),
    )
    .await;
    assert_eq!(oob_status, StatusCode::BAD_REQUEST);

    // 4. X-Forwarded-For rate limit enforcement per distinct client IP
    let valid_payload = json!({
        "nickname": "리미트테스트",
        "daysSurvived": 2,
        "blocksMined": 10,
        "oresSmelted": 1,
        "itemsCrafted": 2,
        "deepestDepth": 5,
        "mobsDefeated": 0,
        "benchTier": 1,
        "customRulesEnabled": false,
    })
    .to_string();
    for attempt in 0..4 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/arcade/blockheads/scores")
                    .header("content-type", "application/json")
                    .header("x-forwarded-for", "203.0.113.77")
                    .body(Body::from(valid_payload.clone()))
                    .expect("req"),
            )
            .await
            .expect("resp");
        if attempt < 3 {
            assert_eq!(resp.status(), StatusCode::CREATED);
        } else {
            assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        }
    }
}

#[tokio::test]
async fn t5_b4_hub_ticker_localizes_blockheads_score_detail_to_korean() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let config = AppConfig::with_web_root(test_web_root());
    let state = AppState::new(repo, config.score_rate_limit, config.event_rate_limit);
    let app = build_router(state, &config);

    let (status, post_body) = send_json(
        &app,
        Method::POST,
        "/api/arcade/blockheads/scores",
        Some(json!({
            "nickname": "티커검증",
            "daysSurvived": 7,
            "blocksMined": 120,
            "oresSmelted": 9,
            "itemsCrafted": 14,
            "deepestDepth": 34,
            "mobsDefeated": 3,
            "benchTier": 4,
            "customRulesEnabled": false,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // DB/API entry.detail preserves pure-English core evaluation string.
    assert_eq!(
        post_body["entry"]["detail"].as_str(),
        Some("Day 7 · Mined 120 · Smelted 9 · Depth 34m")
    );

    let (hub_status, hub_body) = send_json(&app, Method::GET, "/api/hub/summary", None).await;
    assert_eq!(hub_status, StatusCode::OK);
    let recent_events = hub_body["recentEvents"]
        .as_array()
        .expect("recentEvents array");
    let bh_ticker = recent_events
        .iter()
        .filter_map(|ev| ev["message"].as_str())
        .find(|msg| msg.contains("티커검증"))
        .expect("Blockheads ticker entry must appear in /api/hub/summary");

    assert!(
        bh_ticker.contains("7일 생존 · 채굴 120 · 제련 9 · 최대깊이 34m"),
        "expected Korean localized ticker detail, got: {bh_ticker}"
    );
    assert!(
        !bh_ticker.contains("Day 7") && !bh_ticker.contains("Mined "),
        "ticker must not leak raw English detail: {bh_ticker}"
    );
}

