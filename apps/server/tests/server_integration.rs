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
