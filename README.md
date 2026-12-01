# 사랑해요~ ★ 8-BIT Online (Rust + Docker)

뚱이가 비키니시티의 다양한 집을 돌아다니며 4박자 리듬(`사 - 랑 - 해 - 요~`)으로 노래를 부르고, 문전박대를 당하거나 드물게 초콜릿을 판매하는 8-bit 패미컴 감성의 온라인 웹 게임입니다.

## 아키텍처
- **프론트엔드 (`public/`)**: WASM 없이 순수 HTML5 Canvas(`256x192` 픽셀 렌더러) + Web Audio API 8-bit 칩튠 합성기 + 실시간 SSE 클라이언트
- **백엔드 (`src/`)**: Rust (`axum` + `tokio` + `rusqlite` + `tower-http`) 단일 바이너리
  - `src/scoring.rs`: 6집 투어 점수·등급·초콜릿 판매 자격 검증의 단일 권위
  - `src/db.rs`: SQLite WAL 영속 랭킹·통계 저장소 (`spawn_blocking` 격리)
  - `src/realtime.rs`: `broadcast` 채널 + RAII `PresenceGuard` 기반 실시간 SSE 허브
  - `src/rate_limit.rs`: IP별 요청 속도 제한
  - `src/assets.rs`: 내용 해시 기반 정적 자산 핑거프린팅(`/assets/*.<hash>.*` `immutable` 캐시 + HTML `ETag`/`304`)
  - `src/http.rs`: REST API(`/api/health`, `/api/leaderboard?period=all|daily|weekly&category=score|chocolates`, `/api/scores`, `/api/events`), SSE(`/api/stream`, `X-Accel-Buffering: no`), 정적 파일 서빙

## 로컬 실행 및 테스트
```bash
cargo test
cargo run --release
```
환경변수: `HOST` (기본 `0.0.0.0`), `PORT` (기본 `3000`), `DB_PATH` (기본 `data/rankings.db`), `PUBLIC_DIR` (기본 `public`), `CORS_ORIGIN` (선택).

## Docker 배포
1. Docker Compose로 실행하려면 `docker-compose.yml`을 사용합니다.
   ```bash
   cp .env.example .env
   docker compose up -d --build
   ```
2. 단일 `Dockerfile`로 배포할 경우 호스트 영속 볼륨을 컨테이너의 `/app/data`에 마운트하고 `DB_PATH=/app/data/rankings.db`를 유지합니다.
3. 헬스체크 경로는 `GET /api/health`이며, `/api/stream`은 리버스 프록시(Nginx/Traefik 등) 버퍼링 방지 헤더(`X-Accel-Buffering: no`)를 기본 포함합니다.
