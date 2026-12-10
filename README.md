# just-a-little-archive

Rust Workspace 모노레포 기반의 웹 미니게임 아케이드입니다. 단일 Rust (`axum` + `rusqlite`) 바이너리와 단일 SQLite DB로 아케이드 허브 및 게임별 리더보드를 제공하고, **블록헤즈 클래식**은 Rust + `wgpu` (WebGPU 우선 / WebGL2 자동 폴백, 단일 WGSL 셰이더) WASM 엔진으로 구동됩니다.

## 모노레포 구조

```text
just-a-little-archive/
├── Cargo.toml                  # Cargo Workspace 루트
├── Dockerfile                  # ARM64 (OCI A1 Ampere) / x86_64 멀티스테이지 빌드
├── packages/
│   ├── archive-core/           # 공통 도메인 타입 (Nickname, ArcadeGameId, ArcadeEvaluation)
│   └── web-shared/             # 공통 CSS (design-rules) 및 안전 스토리지·리더보드 유틸
├── apps/
│   ├── server/                 # 공통 HTTP · SQLite · SSE · 지문 캐싱 · gzip/br 서버
│   └── hub/                    # 아케이드 허브 프론트엔드 (/)
└── games/
    ├── saranghaeyo/            # 「사랑해요~」 8-bit 방문판매 리듬 게임 (/saranghaeyo)
    ├── maze/                   # 「초코미로」 팩맨 스타일 아케이드 미로 (/maze)
    └── blockheads/             # 「블록헤즈 클래식」 (/blockheads)
        ├── core/               # 순수 Rust v1.6.x 구형 월드 · 광원 · 멀티 BH · 제작 · 전력/열차/제트팩 · 커스텀 룰 · 채점
        ├── wasm/               # wgpu (WebGPU + WebGL2) 512×512 아틀라스 2.5D 렌더러 + wasm-bindgen
        └── web/                # 한국어 HUD · 원형 미니맵 · IndexedDB 저장 · 상자/트레이드/커스텀룰 모달 · Web Audio
```

## 포함된 게임

1. **사랑해요~ (`/saranghaeyo`)**: 8-bit 초콜릿 방문판매 리듬 게임 (9개 정규 스테이지 + 희귀 초콜릿 광팬, 6집 투어 일간/주간/초콜릿 랭킹, SSE 실시간 속보).
2. **초코미로 (`/maze`)**: 대칭 터널 랩어라운드 미로, 4종 AI 유령, 파워 펠릿 콤보, 보너스 과일, 키보드 + 모바일 스와이프·D-패드, 서버 재계산 랭킹.
3. **블록헤즈 클래식 (`/blockheads`)**: *The Blockheads* **v1.6.x** ("Take Flight" & "Custom Rules" 시대) 감성의 100% 오리지널 Rust + `wgpu` 2.5D 구형 랩어라운드 월드 생존기. 최대 5명 멀티 블록헤드 소환 및 독립 행동 큐, 바다·수영·산소·보트, 하늘 부유섬·우주 공간, 구형 탐험 안개 미니맵, 업그레이드 가능 제작대·상자·트레이드 포털(25% 판매 규칙), 구리 전선 전력망·엘리베이터·강철 레일·증기 기관차·제트팩 비행, 커스텀 룰(적용 시 비랭킹 전용) 지원.

## 로컬 빌드 및 실행

```bash
# 1. WASM 타깃 & wasm-bindgen-cli (최초 1회)
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked

# 2. 블록헤즈 WASM 빌드
cargo build -p game-blockheads-wasm --target wasm32-unknown-unknown --release
wasm-bindgen --target web --no-typescript \
  --out-dir games/blockheads/web/pkg \
  target/wasm32-unknown-unknown/release/game_blockheads_wasm.wasm

# 3. 전체 테스트 & 서버 실행
cargo test --workspace --exclude game-blockheads-wasm
cargo run -p archive-server
```

## 주요 API

- `GET /api/health` — 서버 헬스 및 전역 통계
- `GET /api/hub/summary` — 허브용 게임별 1위·기록 수·최근 소식
- `GET /api/leaderboard` / `POST /api/scores` / `POST /api/events` / `GET /api/stream` — 「사랑해요~」 랭킹·속보·SSE
- `GET /api/arcade/{maze|blockheads}/leaderboard` — 아케이드 게임별 TOP 랭킹
- `POST /api/arcade/maze/scores` — 초코미로 서버 재계산 점수 등록
- `POST /api/arcade/blockheads/scores` — 블록헤즈 클래식 표준 월드 생존 기록 등록 (커스텀 룰 월드는 서버에서 비랭킹으로 400 거부)
