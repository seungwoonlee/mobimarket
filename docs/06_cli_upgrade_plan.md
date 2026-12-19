# MobiMarket v1.3.0 — MabinogiMobile CLI 신규 기능 연동 상세 개발 계획

- **작성일**: 2026-12-19
- **기반 버전**: `v1.2.7` → 목표 버전 **`v1.3.0`**
- **작업 브랜치**: `feat/cli-v1.3.0`
- **대상 CLI**: `C:\Nexon\MabinogiMobile\MabinogiMobile_CLI.exe` (갱신: `2026-12-19 01:06`, 총 28개 명령)

---

## 1. 실측 확인된 CLI 응답 스펙 요약

1. **`get_craftable_items`**:
   - 기존 `CriticalSuccessRate`가 시설 미건설 시 **생략**될 수 있음 (`#[serde(default)]` 필수).
   - 신규 필드: `Variant: Option<i64>`, `Reason: Option<String>` (`insufficient_living_skill_level`, `insufficient_facility_level`, `insufficient_decor_score`, `not_enough_ingredient`, `ingredient_locked`, `insufficient_transfer_cost`).
2. **`get_market_price_detail`**:
   - 입력: `{"displayName": "...", "rarity"?: "...", "star"?: i64, "season"?: "..."}`
   - 출력: `DisplayName`, `Rarity?`, `Star?`, `Season?`, `MainAttributeRange?`, `MinAskUnitPrice?`, `MaxAskUnitPrice?`, `AverageUnitPrice?`, `PriceTiers: [{ UnitPrice, Count }]` (최대 3단계).
   - 제약: **1초당 1회 rate limit** (초과 시 `rate_limited` + `retryAfterSeconds`). 품절 시 `MinAskUnitPrice`/`MaxAskUnitPrice` 생략.
3. **`get_market_prices` (`favorites: true`)**:
   - 입력: `{"favorites": true}`
   - 출력: `{"Rows": [MarketRow, ...]}` (이름 모드 `{"Results": [...]}`와 스키마가 다름).
4. **`get_altering_works`**:
   - 출력: `{"completedCount": i64, "works": [{ DisplayName, FacilityName, State, IsCompleted, RemainingSeconds }]}`
5. **`get_currencies`**:
   - 출력: `[{ DisplayName, Amount }]` (`"데카"`, `"골드"`, `"정령의 날개"` 등).

---

## 2. 구현 범위 (우선순위 1~5)

### P0. `get_craftable_items` 파싱 안전성 확보 및 제작 가능 상태 UI 노출
- **파일**: `src/cli/models.rs`, `src/gui/app.rs`
- **변경**:
  - `CraftItem`에 `#[serde(default)] pub critical_success_rate: f64`, `#[serde(default)] pub variant: Option<i64>`, `#[serde(default)] pub reason: Option<String>` 추가.
  - `CraftItem::reason_label(&self) -> Option<&'static str>` 한글 사유 변환 헬퍼 추가.
  - `MobiMarketApp`에 `craft_status_cache: HashMap<String, (bool, Option<String>)>`를 두어, `Refresh` 시 CLI가 연결되어 있으면 제작 가능 여부/사유를 캐싱(DB 스키마 변경 없음).
  - 제작 탭 상세 헤더에 `[제작 가능]` / `[제작 불가: 생활 스킬 레벨 부족]` 등 상태 배지 표시.

### P1. `get_market_price_detail` 온디맨드 호가 3단계 & 평균 거래가 패널
- **파일**: `src/cli/models.rs`, `src/cli/client.rs`, `src/gui/app.rs`
- **변경**:
  - `PriceTier`, `MarketPriceDetail` 모델 및 `CliClient::get_market_price_detail(display_name, rarity, star, season)` 추가.
  - `AppAsyncEvent::PriceDetailCompleted { seq, item_name, result: Result<MarketPriceDetail, String> }` 추가.
  - rate limit 보호: 마지막 호출 시각(`last_detail_fetch_at: Option<Instant>`)을 관리하고 1.1초 이내 중복 호출 시 UI에 안내 표시.
  - 탭 1(시세) 우측 상세 패널에 **`[호가 상세 / 평균가 조회]`** 버튼 추가.
  - 조회 결과 표시:
    - 최근 평균 거래가(`AverageUnitPrice`) vs 현재 최저 매물가(`MinAskUnitPrice`) 괴리율(예: `-5.2% 저평가`, `+12.0% 고평가`).
    - 최저가~최고가 범위(`MinAskUnitPrice` ~ `MaxAskUnitPrice`).
    - 최저 3단계 호가 테이블(`단가`, `수량`, `구간 소계`).
  - 품목 선택이 바뀌면 시퀀스(`price_detail_seq`)를 증가시켜 stale 응답 폐기.

### P1. `get_market_prices` 인게임 즐겨찾기(`favorites: true`) 원클릭 동기화
- **파일**: `src/cli/models.rs`, `src/cli/client.rs`, `src/gui/app.rs`
- **변경**:
  - `FavoriteMarketResponse { #[serde(rename = "Rows", default)] pub rows: Vec<MarketRow> }` 모델 및 `CliClient::get_market_favorites()` 추가.
  - `AppAsyncEvent::SyncGameFavoritesCompleted { added_count: usize, error: Option<String> }` 추가.
  - 탭 3(스펙업 플래너) 및 탭 1(시세) 상단에 **`[인게임 즐겨찾기 동기화]`** 버튼 추가.
  - 클릭 시 인게임 마켓 즐겨찾기 `Rows`를 읽어 미등록 항목만 MobiMarket `favorites` 및 `monitored_items`에 배치 추가하고, 결과를 상태 메시지로 안내. (기존 로컬 찜 항목은 삭제하지 않음.)

### P2. `get_altering_works` 가공 대기열 조회 & 완료 배지
- **파일**: `src/cli/models.rs`, `src/cli/client.rs`, `src/gui/app.rs`
- **변경**:
  - `AlteringWork`, `AlteringWorksResponse` 모델 및 `CliClient::get_altering_works()` 추가.
  - `RefreshPayload`에 `altering_works: Option<AlteringWorksResponse>` 추가 (`cli_connected == true`일 때 1회 조회, 실패 시 기존 값 유지).
  - 상단 탭 4 버튼 라벨에 완료 건수가 있으면 배지 표시: `가공 재료 (완료 15건)`.
  - 탭 4 상단에 시설별 가공 현황 요약 바 표시(예: `금속 가공 시설: 완료 2건`, `약품 가공 시설: 완료 7건` / 진행 중 잔여 시간 최소값).

### P2. `get_currencies` 보유 데카 잔액 & 플래너 부족분 계산
- **파일**: `src/cli/models.rs`, `src/cli/client.rs`, `src/gui/app.rs`
- **변경**:
  - `CurrencyEntry { DisplayName, Amount }` 모델 및 `CliClient::get_currencies()` 추가.
  - `RefreshPayload`에 `deca_balance: Option<i64>` 및 `spirit_wing_balance: Option<i64>` 추가 (`cli_connected == true`일 때 1회 조회, 실패 시 기존 값 유지).
  - 탭 3(스펙업 플래너) KPI 카드에 **`현재 보유 데카`** 및 **`총 견적 대비 부족/잉여 데카`** 표시.

### P3. 버전 업 및 빌드 규칙
- `Cargo.toml` 및 `Cargo.lock` 버전을 `1.2.7` → `1.3.0`으로 업데이트.
- `README.md`의 버전 표기 및 주요 기능 요약 업데이트.

---

## 3. 제외 범위 (안전성 및 범위 통제)
- `execute_crafting`, `execute_altering`, `complete_altering_work`, `execute_gathering`: 매 실행 시 **정령의 날개 5개 소모** 및 실제 게임 조작/이동이 수반되므로, 별도 확인 모달·안전 설계 후 v1.4.0에서 진행.
- `get_market_prices` category 모드 수집 전환: 기존 `names` 청크 수집이 안정적이고 DB 매핑 변경 위험이 크므로 후속 최적화로 보류.

---

## 4. 검증 계획
1. **단위 테스트 추가 (`tests/test_cli_models.rs`)**:
   - `get_craftable_items`: `CriticalSuccessRate` 생략 JSON 파싱 성공 검증, `Variant`/`Reason` 파싱 검증.
   - `get_market_price_detail`: 정상(3단계 호가) 및 품절(Min/Max 생략) JSON 파싱 검증.
   - `get_market_prices` (`favorites: true`): 빈 `Rows` 및 다중 `Rows` 파싱 검증.
   - `get_altering_works`: 완료/진행중 혼합 JSON 파싱 검증.
   - `get_currencies`: `"데카"`, `"정령의 날개"` 추출 검증.
2. **정적 검사 및 전체 테스트**:
   - `cargo clippy --all-targets --no-deps` (경고 0건)
   - `cargo test --all-targets` (`BypassSandbox: true`, 100% 통과)
   - `cargo build --release` (`BypassSandbox: true`, `v1.3.0` 실행 파일 확인)
3. **서브에이전트 리뷰**:
   - 구현 전: 상세 계획 리뷰 및 승인.
   - 구현 후: 최종 `git diff` 코드 리뷰 및 승인.
