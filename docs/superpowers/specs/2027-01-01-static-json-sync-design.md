# 정적 JSON 공유 시세 배포 및 앱 동기화 설계 (B안)

## 1. 목적 및 배경
- 현재 시세 데이터([mobi_market.db](file:///v:/workspace/MobiMarket/target/release/mobi_market.db))는 로컬 전용으로 **3.99 MB (46일치, 20,665건)** 수준이다.
- 1단계(연습/검증)로 서버 운영 부담이 없는 **GitHub Pages 정적 JSON 배포**를 구성하고, 각 사용자의 MobiMarket 앱이 원격 JSON을 GET으로 내려받아 로컬 SQLite에 중복 없이 병합하도록 한다.
- 이후 양방향 크라우드소싱이 필요해지면 Cloudflare Workers + D1 + R2 단계로 확장한다.

## 2. 목표 / 비목표
### 목표
- GitHub Pages로 웹 시세 뷰어(`index.html`), 웹용 데이터(`market_data.json`), 앱 동기화용 공유 시세(`shared_market.json`)를 자동 배포한다.
- 앱 헤더의 `공유 시세 받기` 버튼으로 원격 `shared_market.json`을 받아 로컬 DB에 중복 없이 병합한다.
- 기존 개인 데이터(`favorites`, `'사용자 추가'` 품목, 로컬 레시피의 `Owned`)는 절대 덮어쓰지 않는다.
- **Zero-Dependency 유지**: `Cargo.toml`에 외부 HTTP 크레이트를 추가하지 않는다.

### 비목표
- 일반 사용자의 앱에서 원격으로 시세를 업로드하는 기능(쓰기 API).
- 기존 DB 스키마(`market_snapshots`, `recipes`) 변경 및 마이그레이션.
- 앱 시작 시 자동 강제 동기화(이번 1단계는 수동 버튼 트리거로 단순 유지).

## 3. 접근 방식 및 결정
| 선택지 | 판단 | 이유 |
| --- | --- | --- |
| A. 배포만 구성 | 기각 | 사용자 요청(B안)에 따라 앱 수신까지 포함 |
| **B. GitHub Pages + `curl.exe` + `BundledSeedPayload` 재사용** | **채택** | `Cargo.toml` 변경 0줄, 기존 정제 스키마/파서 100% 재사용, 바이너리 크기 증가 0 KB |
| C. `ureq`/`reqwest` 의존성 추가 | 기각 | 오프라인 환경·컴파일 시간·바이너리 크기(`opt-level = "z"`) 측면에서 과함 |

## 4. 상세 설계

### 4.1 배포 워크플로 (`.github/workflows/deploy-pages.yml`)
- 트리거: `main` 브랜치 push (`web/**`, `data/bundled_seed.json`, 워크플로 파일 변경 시) 및 `workflow_dispatch`.
- 빌드 단계:
  - `_site/` 디렉터리 생성
  - `web/index.html`, `web/market_data.json` 복사
  - `data/bundled_seed.json` → `_site/shared_market.json` 복사
- `actions/upload-pages-artifact` + `actions/deploy-pages`로 GitHub Pages 배포.
- 결과 URL:
  - 웹 뷰어: `https://seungwoonlee.github.io/mobimarket/`
  - 웹 JSON: `https://seungwoonlee.github.io/mobimarket/market_data.json`
  - 앱 공유 JSON: `https://seungwoonlee.github.io/mobimarket/shared_market.json`

### 4.2 설정 (`src/config.rs`)
- `pub const SHARED_MARKET_URL: &str = "https://seungwoonlee.github.io/mobimarket/shared_market.json";`
- `pub fn get_shared_market_url() -> String`: 환경변수 `MOBIMARKET_SHARED_URL`이 비어있지 않으면 우선 사용, 아니면 `SHARED_MARKET_URL` 반환.

### 4.3 원격 JSON 가져오기 (`src/store/shared_sync.rs`)
- `pub async fn fetch_shared_market_json(url: &str) -> Result<String, String>`
- URL scheme이 `https://` 또는 `http://`로 시작하는지 사전 검증 (인자 주입/비허용 스킴 차단).
- `tokio::task::spawn_blocking` 내에서 `curl.exe -fsSL --max-time 15 -- <url>` 실행 (Windows에서는 `CREATE_NO_WINDOW` 플래그 적용, 비Windows에서는 `curl`).
- 종료 코드 실패 시 stderr 앞 200자를 포함한 한글 에러 반환.
- 응답 본문 크기 안전 상한(20 MB) 체크.

### 4.4 DB 중복 방지 병합 (`src/store/repository.rs`)
- `pub async fn merge_shared_json(&self, json_str: &str) -> Result<(usize, usize)>`
- `BundledSeedPayload` 구조체를 그대로 역직렬화 (Mutex 락 바깥에서 JSON 파싱).
- 트랜잭션 내에서:
  - `recipes`: `INSERT OR IGNORE`로 기존 레시피 보존, 없는 레시피와 재료(`monitored_items`, `'재료'`)만 추가.
  - `market_snapshots`: 기존 `(item_name, scraped_at)` 집합을 1회 쿼리로 `HashSet<(String, String)>`에 로드하고, 없는 쌍만 `INSERT` + 삽입 즉시 `HashSet`에 추가(페이로드 내부 중복까지 방지).
- 반환값: `(inserted_recipes, inserted_snapshots)`.

### 4.5 GUI 연동 (`src/gui/app.rs`)
- 상태 필드 추가:
  - `is_syncing_shared: bool`
  - `shared_sync_notice: Option<(String, bool)>` (메시지, 성공 여부) — 잠시 표시하거나 툴팁/라벨로 노출
- `AppAsyncEvent::SharedMarketSynced { recipes_added: usize, snapshots_added: usize, error: Option<String> }`
- 헤더 우측(`최저가 지금 수집` 버튼 왼쪽)에 `공유 시세 받기` 버튼 추가.
  - 클릭 시 `is_syncing_shared = true`, `tokio::spawn`으로 `fetch_shared_market_json` → `db.merge_shared_json` 실행.
  - 완료 시 `is_syncing_shared = false`, 성공/실패 메시지 반영 후 기존 `trigger_refresh(ctx)` 호출해 캐시 갱신.

## 5. 테스트 계획
- `tests/test_shared_sync.rs`:
  1. 빈 DB에 공유 JSON 병합 시 레시피·스냅샷·모니터링 품목 정상 적재
  2. 동일 JSON 재병합 시 `(0, 0)` 반환 (중복 삽입 0건)
  3. 페이로드 내부 중복 `(item_name, scraped_at)` 제거 확인
  4. 기존 `favorites` 및 로컬 `'사용자 추가'` 품목 보존 확인
  5. 잘못된 JSON 파싱 에러 반환 및 DB 무결성 유지
  6. `fetch_shared_market_json`의 비허용 스킴(`file://`) 차단 확인
