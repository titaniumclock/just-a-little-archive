use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use archive_core::{ArcadeGameId, Nickname};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path as RoutePath, Query, State};
use axum::http::header::{CACHE_CONTROL, HeaderName, HeaderValue};
use axum::http::{Extensions, HeaderMap, Method, StatusCode, Uri};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use futures_core::Stream;
use game_blockheads_core::{BlockheadsRunInput, evaluate_blockheads_run};
use game_maze::{MazeRunInput, evaluate_maze_run};
use game_saranghaeyo::{RoundInput, StageId, evaluate_tour};
use serde::{Deserialize, Serialize};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};

use crate::assets::StaticAssets;
use crate::db::{
    ArcadeRankedEntry, DbError, GameSummary, GlobalStats, LeaderboardCategory, LeaderboardPeriod,
    RankedEntry, RankingRepository, StatCounter,
};
use crate::rate_limit::RateLimiter;
use crate::realtime::{PresenceGuard, RealtimeHub, StreamEvent, TickerEvent, TickerKind};

const SCORE_BODY_LIMIT: usize = 8 * 1024;
const EVENT_BODY_LIMIT: usize = 2 * 1024;
const DEFAULT_LEADERBOARD_LIMIT: usize = 20;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub web_root: PathBuf,
    pub cors_origin: Option<String>,
    pub score_rate_limit: u32,
    pub event_rate_limit: u32,
}

impl AppConfig {
    pub fn with_web_root(web_root: PathBuf) -> Self {
        Self {
            web_root,
            cors_origin: None,
            score_rate_limit: 20,
            event_rate_limit: 40,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub repo: RankingRepository,
    pub hub: Arc<RealtimeHub>,
    pub score_limiter: Arc<RateLimiter>,
    pub event_limiter: Arc<RateLimiter>,
}

impl AppState {
    pub fn new(repo: RankingRepository, score_rate_limit: u32, event_rate_limit: u32) -> Self {
        Self {
            repo,
            hub: RealtimeHub::new(),
            score_limiter: Arc::new(RateLimiter::new(Duration::from_secs(60), score_rate_limit)),
            event_limiter: Arc::new(RateLimiter::new(Duration::from_secs(10), event_rate_limit)),
        }
    }
}

pub fn build_router(state: AppState, config: &AppConfig) -> Router {
    let api_router = Router::new()
        .route("/health", get(health_handler))
        .route("/hub/summary", get(hub_summary_handler))
        .route("/leaderboard", get(leaderboard_handler))
        .route(
            "/scores",
            post(submit_score_handler).layer(DefaultBodyLimit::max(SCORE_BODY_LIMIT)),
        )
        .route(
            "/events",
            post(submit_event_handler).layer(DefaultBodyLimit::max(EVENT_BODY_LIMIT)),
        )
        .route("/stream", get(stream_handler))
        .route(
            "/arcade/{game_id}/leaderboard",
            get(arcade_leaderboard_handler),
        )
        .route(
            "/arcade/maze/scores",
            post(submit_maze_score_handler).layer(DefaultBodyLimit::max(SCORE_BODY_LIMIT)),
        )
        .route(
            "/arcade/blockheads/scores",
            post(submit_blockheads_score_handler).layer(DefaultBodyLimit::max(SCORE_BODY_LIMIT)),
        )
        .with_state(state);

    let api_router = match config.cors_origin.as_deref() {
        Some("*") => api_router.layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
                .allow_headers(Any),
        ),
        Some(origin) => {
            if let Ok(value) = HeaderValue::from_str(origin) {
                api_router.layer(
                    CorsLayer::new()
                        .allow_origin(value)
                        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
                        .allow_headers(Any),
                )
            } else {
                api_router
            }
        }
        None => api_router,
    };

    let mut router = Router::new().nest("/api", api_router);

    match StaticAssets::load(&config.web_root) {
        Ok(loaded) => {
            let assets = Arc::new(loaded);
            let static_routes = Router::new()
                .route("/", get(page_asset_handler))
                .route("/index.html", get(page_asset_handler))
                .route("/saranghaeyo", get(page_asset_handler))
                .route("/games/saranghaeyo", get(page_asset_handler))
                .route("/maze", get(page_asset_handler))
                .route("/games/maze", get(page_asset_handler))
                .route("/blockheads", get(page_asset_handler))
                .route("/games/blockheads", get(page_asset_handler))
                .route("/assets/{filename}", get(fingerprinted_asset_handler))
                .route("/shared/styles.css", get(legacy_asset_handler))
                .route("/shared/archive.js", get(legacy_asset_handler))
                .route("/hub/hub.js", get(legacy_asset_handler))
                .route("/games/saranghaeyo/game.js", get(legacy_asset_handler))
                .route("/games/saranghaeyo/audio.js", get(legacy_asset_handler))
                .route("/games/saranghaeyo/renderer.js", get(legacy_asset_handler))
                .route("/games/saranghaeyo/scoring.js", get(legacy_asset_handler))
                .route("/games/maze/maze.js", get(legacy_asset_handler))
                .route("/games/blockheads/locale_ko.js", get(legacy_asset_handler))
                .route("/games/blockheads/storage.js", get(legacy_asset_handler))
                .route("/games/blockheads/minimap.js", get(legacy_asset_handler))
                .route("/games/blockheads/audio.js", get(legacy_asset_handler))
                .route("/games/blockheads/blockheads.js", get(legacy_asset_handler))
                .route(
                    "/games/blockheads/pkg/game_blockheads_wasm.js",
                    get(legacy_asset_handler),
                )
                .route(
                    "/games/blockheads/pkg/game_blockheads_wasm_bg.wasm",
                    get(legacy_asset_handler),
                )
                .with_state(assets);
            router = router.merge(static_routes);
        }
        Err(err) => {
            tracing::error!(error = %err, web_root = %config.web_root.display(), "failed to load monorepo static assets");
        }
    }

    router
        .layer(CompressionLayer::new().quality(tower_http::CompressionLevel::Fastest))
        .layer(middleware::map_response(default_no_cache_header))
}

async fn page_asset_handler(
    State(assets): State<Arc<StaticAssets>>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let key = match uri.path() {
        "/" | "/index.html" => "hub",
        "/saranghaeyo" | "/games/saranghaeyo" => "saranghaeyo",
        "/maze" | "/games/maze" => "maze",
        "/blockheads" | "/games/blockheads" => "blockheads",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    assets
        .serve_page(key, &headers)
        .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
}

async fn fingerprinted_asset_handler(
    State(assets): State<Arc<StaticAssets>>,
    RoutePath(filename): RoutePath<String>,
    headers: HeaderMap,
) -> Response {
    let path = format!("/assets/{filename}");
    assets
        .serve_fingerprinted(&path, &headers)
        .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
}

async fn legacy_asset_handler(
    State(assets): State<Arc<StaticAssets>>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    assets
        .serve_legacy(uri.path(), &headers)
        .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
}

async fn default_no_cache_header(mut response: Response) -> Response {
    response
        .headers_mut()
        .entry(CACHE_CONTROL)
        .or_insert_with(|| HeaderValue::from_static("no-cache"));
    response
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    ok: bool,
    online_count: usize,
    stats: GlobalStats,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HubSummaryResponse {
    online_count: usize,
    games: Vec<GameSummary>,
    recent_events: Vec<TickerEvent>,
}

#[derive(Deserialize)]
struct LeaderboardQuery {
    limit: Option<usize>,
    period: Option<LeaderboardPeriod>,
    category: Option<LeaderboardCategory>,
}

#[derive(Deserialize)]
struct ArcadeLeaderboardQuery {
    limit: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LeaderboardResponse {
    period: LeaderboardPeriod,
    category: LeaderboardCategory,
    online_count: usize,
    stats: GlobalStats,
    leaderboard: Vec<RankedEntry>,
    recent_events: Vec<TickerEvent>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArcadeLeaderboardResponse {
    game_id: ArcadeGameId,
    leaderboard: Vec<ArcadeRankedEntry>,
}

#[derive(Deserialize)]
struct SubmitScoreRequest {
    nickname: String,
    rounds: Vec<RoundInput>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmitScoreResponse {
    entry: RankedEntry,
    stats: GlobalStats,
    leaderboard: Vec<RankedEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmitMazeScoreRequest {
    nickname: String,
    #[serde(flatten)]
    run: MazeRunInput,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmitBlockheadsScoreRequest {
    nickname: String,
    #[serde(flatten)]
    run: BlockheadsRunInput,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmitArcadeScoreResponse {
    entry: ArcadeRankedEntry,
    leaderboard: Vec<ArcadeRankedEntry>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ActivityEventKind {
    Sold,
    Slammed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmitEventRequest {
    #[serde(rename = "type")]
    kind: ActivityEventKind,
    stage_id: StageId,
    nickname: Option<String>,
}

#[derive(Serialize)]
struct SubmitEventResponse {
    ok: bool,
    stats: GlobalStats,
}

#[derive(Serialize)]
struct ErrorResponse {
    error: String,
}

enum ApiError {
    BadRequest(String),
    TooManyRequests(String),
    Internal(DbError),
}

impl From<DbError> for ApiError {
    fn from(err: DbError) -> Self {
        Self::Internal(err)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            Self::BadRequest(msg) => (StatusCode::BAD_REQUEST, Json(ErrorResponse { error: msg })).into_response(),
            Self::TooManyRequests(msg) => (
                StatusCode::TOO_MANY_REQUESTS,
                Json(ErrorResponse { error: msg }),
            )
                .into_response(),
            Self::Internal(err) => {
                tracing::error!(error = %err, "internal database error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse {
                        error: "internal server error".to_owned(),
                    }),
                )
                    .into_response()
            }
        }
    }
}

fn extract_client_ip(headers: &HeaderMap, extensions: &Extensions) -> IpAddr {
    if let Some(forwarded) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        && let Some(first) = forwarded.split(',').next().map(str::trim)
        && let Ok(ip) = first.parse::<IpAddr>()
    {
        return ip;
    }
    if let Some(ConnectInfo(addr)) = extensions.get::<ConnectInfo<SocketAddr>>() {
        return addr.ip();
    }
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

async fn health_handler(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    let stats = state.repo.get_global_stats().await?;
    Ok(Json(HealthResponse {
        ok: true,
        online_count: state.hub.online_count(),
        stats,
    }))
}

async fn hub_summary_handler(
    State(state): State<AppState>,
) -> Result<Json<HubSummaryResponse>, ApiError> {
    let games = state.repo.get_hub_summary().await?;
    Ok(Json(HubSummaryResponse {
        online_count: state.hub.online_count(),
        games,
        recent_events: state.hub.recent_ticker(),
    }))
}

async fn leaderboard_handler(
    State(state): State<AppState>,
    Query(query): Query<LeaderboardQuery>,
) -> Result<Json<LeaderboardResponse>, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_LEADERBOARD_LIMIT);
    let period = query.period.unwrap_or_default();
    let category = query.category.unwrap_or_default();
    let (leaderboard, stats) = state
        .repo
        .get_filtered_leaderboard_and_stats(limit, period, category)
        .await?;
    Ok(Json(LeaderboardResponse {
        period,
        category,
        online_count: state.hub.online_count(),
        stats,
        leaderboard,
        recent_events: state.hub.recent_ticker(),
    }))
}

async fn arcade_leaderboard_handler(
    State(state): State<AppState>,
    RoutePath(game_id): RoutePath<ArcadeGameId>,
    Query(query): Query<ArcadeLeaderboardQuery>,
) -> Result<Json<ArcadeLeaderboardResponse>, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_LEADERBOARD_LIMIT);
    let leaderboard = state.repo.get_arcade_leaderboard(game_id, limit).await?;
    Ok(Json(ArcadeLeaderboardResponse {
        game_id,
        leaderboard,
    }))
}

async fn submit_score_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<SubmitScoreRequest>,
) -> Result<(StatusCode, Json<SubmitScoreResponse>), ApiError> {
    let ip = extract_client_ip(&headers, &extensions);
    if !state.score_limiter.allow(ip) {
        return Err(ApiError::TooManyRequests(
            "rate limit exceeded; retry shortly".to_owned(),
        ));
    }

    let nickname =
        Nickname::parse(&payload.nickname).map_err(|err| ApiError::BadRequest(err.to_string()))?;
    let evaluation =
        evaluate_tour(&payload.rounds).map_err(|err| ApiError::BadRequest(err.to_string()))?;

    let (entry, stats, leaderboard) = state
        .repo
        .add_score(nickname, evaluation, DEFAULT_LEADERBOARD_LIMIT)
        .await?;

    state.hub.broadcast_leaderboard(leaderboard.clone(), stats);
    let ticker_msg = format!(
        "{}님이 6집 투어 {}점 ({}등급 · 초콜릿 {}개)으로 {}위 달성!",
        entry.nickname,
        entry.score,
        entry.grade.as_str(),
        entry.chocolates_sold,
        entry.rank,
    );
    state.hub.push_ticker(TickerKind::Rank, ticker_msg);

    Ok((
        StatusCode::CREATED,
        Json(SubmitScoreResponse {
            entry,
            stats,
            leaderboard,
        }),
    ))
}

async fn submit_maze_score_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<SubmitMazeScoreRequest>,
) -> Result<(StatusCode, Json<SubmitArcadeScoreResponse>), ApiError> {
    let ip = extract_client_ip(&headers, &extensions);
    if !state.score_limiter.allow(ip) {
        return Err(ApiError::TooManyRequests(
            "rate limit exceeded; retry shortly".to_owned(),
        ));
    }

    let nickname =
        Nickname::parse(&payload.nickname).map_err(|err| ApiError::BadRequest(err.to_string()))?;
    let evaluation =
        evaluate_maze_run(&payload.run).map_err(|err| ApiError::BadRequest(err.to_string()))?;

    let (entry, leaderboard) = state
        .repo
        .add_arcade_score(
            ArcadeGameId::Maze,
            nickname,
            evaluation,
            DEFAULT_LEADERBOARD_LIMIT,
        )
        .await?;

    let ticker_msg = format!(
        "[{}] {}님이 {}점 ({})으로 {}위!",
        ArcadeGameId::Maze.display_name(),
        entry.nickname,
        entry.score,
        entry.detail,
        entry.rank,
    );
    state.hub.push_ticker(TickerKind::Rank, ticker_msg);

    Ok((
        StatusCode::CREATED,
        Json(SubmitArcadeScoreResponse { entry, leaderboard }),
    ))
}

async fn submit_blockheads_score_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<SubmitBlockheadsScoreRequest>,
) -> Result<(StatusCode, Json<SubmitArcadeScoreResponse>), ApiError> {
    let ip = extract_client_ip(&headers, &extensions);
    if !state.score_limiter.allow(ip) {
        return Err(ApiError::TooManyRequests(
            "rate limit exceeded; retry shortly".to_owned(),
        ));
    }

    let nickname =
        Nickname::parse(&payload.nickname).map_err(|err| ApiError::BadRequest(err.to_string()))?;
    let evaluation = evaluate_blockheads_run(&payload.run)
        .map_err(|err| ApiError::BadRequest(err.to_string()))?;

    let (entry, leaderboard) = state
        .repo
        .add_arcade_score(
            ArcadeGameId::Blockheads,
            nickname,
            evaluation,
            DEFAULT_LEADERBOARD_LIMIT,
        )
        .await?;

    let ticker_detail = format_blockheads_ticker_detail(&payload.run);
    let ticker_msg = format!(
        "[{}] {}님이 {}점 ({})으로 {}위!",
        ArcadeGameId::Blockheads.display_name(),
        entry.nickname,
        entry.score,
        ticker_detail,
        entry.rank,
    );
    state.hub.push_ticker(TickerKind::Rank, ticker_msg);

    Ok((
        StatusCode::CREATED,
        Json(SubmitArcadeScoreResponse { entry, leaderboard }),
    ))
}

fn format_blockheads_ticker_detail(run: &BlockheadsRunInput) -> String {
    format!(
        "{}일 생존 · 채굴 {} · 제련 {} · 최대깊이 {}m",
        run.days_survived, run.blocks_mined, run.ores_smelted, run.deepest_depth
    )
}

async fn submit_event_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<SubmitEventRequest>,
) -> Result<Json<SubmitEventResponse>, ApiError> {
    let ip = extract_client_ip(&headers, &extensions);
    if !state.event_limiter.allow(ip) {
        return Err(ApiError::TooManyRequests(
            "event rate limit exceeded".to_owned(),
        ));
    }

    let nickname = Nickname::parse_or_default(payload.nickname.as_deref(), "익명 뚱이");
    let house_name = payload.stage_id.display_house_name();

    let (counter, ticker_kind, message) = match payload.kind {
        ActivityEventKind::Sold => (
            StatCounter::TotalSold,
            TickerKind::Sold,
            format!("{}님이 [{}]에서 초콜릿을 팔았습니다!", nickname.as_str(), house_name),
        ),
        ActivityEventKind::Slammed => (
            StatCounter::TotalSlammed,
            TickerKind::Slammed,
            format!("{}님이 [{}]에서 문전박대 당했습니다!", nickname.as_str(), house_name),
        ),
    };

    let stats = state.repo.increment_counter(counter, 1).await?;
    state.hub.broadcast_stats(stats);
    state.hub.push_ticker(ticker_kind, message);

    Ok(Json(SubmitEventResponse { ok: true, stats }))
}

struct LiveSseStream {
    _guard: PresenceGuard,
    initial: Option<Event>,
    rx: BroadcastStream<StreamEvent>,
}

impl Stream for LiveSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some(event) = self.initial.take() {
            return Poll::Ready(Some(Ok(event)));
        }

        loop {
            let next = Pin::new(&mut self.rx).poll_next(cx);
            match next {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(skipped)))) => {
                    tracing::warn!(skipped, "sse subscriber lagged behind broadcast");
                    continue;
                }
                Poll::Ready(Some(Ok(stream_event))) => {
                    let Ok(data) = stream_event.to_json_payload() else {
                        continue;
                    };
                    let event = Event::default()
                        .event(stream_event.event_name())
                        .data(data);
                    return Poll::Ready(Some(Ok(event)));
                }
            }
        }
    }
}

async fn stream_handler(State(state): State<AppState>) -> Result<Response, ApiError> {
    let (guard, rx) = state.hub.connect();
    let (leaderboard, stats) = state
        .repo
        .get_leaderboard_and_stats(DEFAULT_LEADERBOARD_LIMIT)
        .await?;

    let init_payload = serde_json::to_string(&LeaderboardResponse {
        period: LeaderboardPeriod::All,
        category: LeaderboardCategory::Score,
        online_count: state.hub.online_count(),
        stats,
        leaderboard,
        recent_events: state.hub.recent_ticker(),
    })
    .unwrap_or_else(|_| "{}".to_owned());

    let stream = LiveSseStream {
        _guard: guard,
        initial: Some(Event::default().event("init").data(init_payload)),
        rx: BroadcastStream::new(rx),
    };

    let sse = Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(25))
            .text("heartbeat"),
    );

    let mut response = sse.into_response();
    let headers = response.headers_mut();
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    // Prevent Nginx/Traefik reverse proxies from buffering SSE frames.
    headers.insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(response)
}
