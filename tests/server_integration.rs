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

use patrick_saranghaeyo_online::db::{DbLocation, RankingRepository};
use patrick_saranghaeyo_online::http::{AppConfig, AppState, build_router};

fn test_public_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("public")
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
async fn rest_api_enforces_scoring_contract_ordering_and_static_assets() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let config = AppConfig::with_public_dir(test_public_dir());
    let state = AppState::new(repo, config.score_rate_limit, config.event_rate_limit);
    let app = build_router(state, &config);

    // 1. Health endpoint
    let (status, health) = send_json(&app, Method::GET, "/api/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["ok"], true);
    assert_eq!(health["stats"]["totalSlammed"], 0);

    // 2. Valid score submission ignores spoofed client score and recomputes 4350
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
    assert_eq!(p1["entry"]["chocolatesSold"], 1);
    assert_eq!(p1["entry"]["grade"], "S");
    assert_eq!(p1["entry"]["rank"], 1);

    // 3. Higher score (2 sales -> 4650) takes rank 1
    let (status, p2) = send_json(
        &app,
        Method::POST,
        "/api/scores",
        Some(json!({
            "nickname": "초코마스터",
            "rounds": perfect_tour_json(&[2, 4]),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(p2["entry"]["score"], 4650);
    assert_eq!(p2["entry"]["rank"], 1);

    // 4. Rejects wrong round count and invalid note grades
    let (bad_status, _) = send_json(
        &app,
        Method::POST,
        "/api/scores",
        Some(json!({
            "nickname": "해커",
            "rounds": [{ "stageId": "sub_normal", "notes": ["perfect", "perfect", "perfect", "perfect"] }],
        })),
    )
    .await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);

    // 5. Activity events increment global stats
    let (ev1_status, _) = send_json(
        &app,
        Method::POST,
        "/api/events",
        Some(json!({ "type": "sold", "stageId": "pine_choco", "nickname": "뚱이1호" })),
    )
    .await;
    assert_eq!(ev1_status, StatusCode::OK);

    let (ev2_status, _) = send_json(
        &app,
        Method::POST,
        "/api/events",
        Some(json!({ "type": "slammed", "stageId": "anchor_gym", "nickname": "뚱이1호" })),
    )
    .await;
    assert_eq!(ev2_status, StatusCode::OK);

    let (lb_status, lb) = send_json(&app, Method::GET, "/api/leaderboard?limit=10", None).await;
    assert_eq!(lb_status, StatusCode::OK);
    assert_eq!(lb["leaderboard"][0]["nickname"], "초코마스터");
    assert_eq!(lb["leaderboard"][1]["nickname"], "뚱이1호");
    assert_eq!(lb["stats"]["totalSold"], 1);
    assert_eq!(lb["stats"]["totalSlammed"], 1);
    assert_eq!(lb["stats"]["totalTours"], 2);

    // 6. Static frontend files served and path traversal blocked
    for path in ["/", "/styles.css", "/audio.js", "/renderer.js", "/game.js", "/scoring.js"] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).expect("req"))
            .await
            .expect("static resp");
        assert_eq!(resp.status(), StatusCode::OK, "expected 200 for {path}");
    }

    let traversal = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/..%2FCargo.toml")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("traversal resp");
    assert!(
        traversal.status() == StatusCode::NOT_FOUND
            || traversal.status() == StatusCode::BAD_REQUEST
            || traversal.status() == StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn sse_stream_sets_proxy_headers_pushes_live_events_and_cleans_up_presence() {
    let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");
    let config = AppConfig::with_public_dir(test_public_dir());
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

    assert!(first_chunk.contains("200 OK"), "unexpected response: {first_chunk}");
    assert!(
        first_chunk.to_ascii_lowercase().contains("x-accel-buffering: no"),
        "missing proxy anti-buffering header: {first_chunk}"
    );
    assert!(first_chunk.contains("event: init"), "missing init frame: {first_chunk}");
    assert_eq!(hub.online_count(), 1);

    // Trigger live event over HTTP and confirm SSE subscriber receives it
    let mut post_conn = TcpStream::connect(addr).await.expect("connect post");
    let body = r#"{"type":"sold","stageId":"pine_choco","nickname":"러스트뚱이"}"#;
    let raw_post = format!(
        "POST /api/events HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    post_conn.write_all(raw_post.as_bytes()).await.expect("send post");
    let mut post_resp = String::new();
    post_conn.read_to_string(&mut post_resp).await.expect("read post");
    assert!(post_resp.contains("200 OK"), "event post failed: {post_resp}");

    let mut collected = first_chunk;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while !collected.contains("event: ticker") && tokio::time::Instant::now() < deadline {
        let m = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
            .await
            .expect("sse event timeout")
            .expect("read event");
        if m == 0 {
            break;
        }
        collected.push_str(&String::from_utf8_lossy(&buf[..m]));
    }
    assert!(collected.contains("event: ticker"), "missing ticker push: {collected}");
    assert!(collected.contains("러스트뚱이"), "missing nickname in ticker: {collected}");

    // Drop SSE socket and confirm PresenceGuard decrements online_count back to 0
    drop(stream);
    for _ in 0..30 {
        if hub.online_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(hub.online_count(), 0, "PresenceGuard failed to decrement online_count on disconnect");

    server_task.abort();
}
