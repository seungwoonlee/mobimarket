# MobiMarket 코드 리뷰 보고서 (v1.2.6)

- **리뷰 일시**: 2026-12-13
- **대상 버전**: `v1.2.6` (커밋 `82790ff`)
- **정적 검사 결과**:
  - `cargo check --all-targets`: 통과
  - `cargo clippy --all-targets --no-deps`: 코드 경고 0건 통과
  - `cargo test`: 현재 셸 환경에 MSVC `link.exe` 미설치로 링크 단계 실패 (런타임 테스트 미실행)

---

## 1. 총평 및 강점

핵심 비동기 파이프라인, SQLite N+1 쿼리 최적화, 동시 수집 방지 설계가 탄탄하게 구현되어 있습니다.

1. **비동기/동기 경계 분리 (`src/store/repository.rs`)**
   - `Database::with_conn`([repository.rs:303-315](../src/store/repository.rs#L303-L315))이 `tokio::task::spawn_blocking`을 통해 동기 `rusqlite` I/O를 별도 스레드 풀로 오프로딩하여 GUI 메인 스레드 블로킹을 방지합니다.
2. **중복 수집 방지 및 RAII 보호 (`src/collector/mod.rs`)**
   - `Collector::run_once`([mod.rs:49-60](../src/collector/mod.rs#L49-L60))에서 `AtomicBool::compare_exchange`와 `CollectingGuard`(`Drop` 구현)를 조합해 작업 취소·패닉 상황에서도 `is_collecting` 플래그가 안전하게 해제됩니다.
3. **SQLite 윈도우 함수 및 멱등 마이그레이션 (`src/store/repository.rs`)**
   - `get_all_latest_price_map`, `get_all_snapshots_grouped`에서 `ROW_NUMBER()` 윈도우 함수를 사용해 N+1 쿼리를 제거했습니다.
   - `PRAGMA user_version` 기반 트랜잭션 마이그레이션([repository.rs:161-213](../src/store/repository.rs#L161-L213))으로 이중 보정을 차단합니다.
4. **Stale 비동기 응답 차단 (`src/gui/app.rs`)**
   - `search_seq`, `calc_seq`, `all_compare_seq` 시퀀스 번호를 통해 뒤늦게 도착한 이전 비동기 작업 결과를 UI에 반영하지 않고 폐기합니다.

---

## 2. 버그 및 안정성 개선 포인트

### 2.1 `trigger_refresh` 동시 경합 시퀀스 가드 부재 (우선순위: 높음)
- **위치**: [src/gui/app.rs:400-404](../src/gui/app.rs#L400-L404), [src/gui/app.rs:269-291](../src/gui/app.rs#L269-L291)
- **현상**: `search_seq`, `calc_seq`, `all_compare_seq`와 달리 `RefreshCompleted`에는 시퀀스 가드가 없습니다. `trigger_refresh(true)`(팝업 재시도)는 `self.is_refreshing`이 `true`여도 통과하므로, 기존 `trigger_refresh(false)`와 겹쳐 실행될 경우 먼저 완료된 작업이 `is_refreshing = false`를 풀거나 늦게 도착한 이전 응답이 최신 UI 상태를 덮어쓸 수 있습니다.
- **권장 수정**: `refresh_seq: u64`를 추가해 최신 요청 시퀀스만 상태에 반영하도록 가드합니다.

### 2.2 `Collector::run_once` 내 N+1 DB 왕복 및 `O(N^2)` 중복 체크 (우선순위: 중간)
- **위치**: [src/collector/mod.rs:100-145](../src/collector/mod.rs#L100-L145)
- **현상**:
  - 레시피 동기화 루프에서 매 재료마다 `add_monitored_item_ignore`를 개별 `spawn_blocking`으로 호출해 불필요한 DB 트랜잭션 왕복이 발생합니다.
  - 수집 대상 목록 병합 시 `names.contains(...)`를 루프마다 호출하여 `O(N^2)` 선형 탐색이 수행됩니다.
- **권장 수정**:
  - `Database`에 배치 트랜잭션 등록 메서드를 추가해 단일 `with_conn` 호출로 처리합니다.
  - `HashSet<String>`으로 중복을 제거한 뒤 `Vec<String>`으로 변환합니다.

### 2.3 소량 제작 시 기대 재료량 `ceil()` 과대계상 가능성 (우선순위: 중간)
- **위치**: [src/calculator/mod.rs:275-279](../src/calculator/mod.rs#L275-L279)
- **현상**: `expected_req = ((ing.required as f64) * expected_attempts).ceil() as i64;`로 올림 처리되어, 예를 들어 `craft_count = 1`, `success_rate = 90%`, `required = 1`일 때 `expected_attempts ≈ 1.11`이 올림되면서 재료가 **2개(원가 2배)**로 산출됩니다.
- **권장 수정**: 기대 원가 합산에는 소수점 기대값(`expected_attempts * required * unit_price`)을 사용하고, 실제 구매/부족 수량 표시와 기대 원가를 구분하는 것을 검토합니다.

### 2.4 CLI 실행 경로 하드코딩 (우선순위: 중간)
- **위치**: [src/config.rs:3](../src/config.rs#L3)
- **현상**: `CLI_PATH`가 `C:\Nexon\MabinogiMobile\MabinogiMobile_CLI.exe` 컴파일 타임 상수로 고정되어 있어 다른 드라이브나 경로에 게임이 설치된 환경에서 동작하지 않습니다.
- **권장 수정**: 환경변수(`MOBIMARKET_CLI_PATH`), 설정 파일, 또는 실행 중인 프로세스 경로 탐색 fallback을 지원합니다.

---

## 3. 성능 개선 포인트

### 3.1 매 프레임 반복되는 날짜 문자열 파싱 (우선순위: 높음)
- **위치**: [src/gui/app.rs:809-855](../src/gui/app.rs#L809-L855), [src/gui/app.rs:3494-3498](../src/gui/app.rs#L3494-L3498)
- **현상**: `view_market_prices`와 `view_timing_analysis`가 렌더링될 때마다 각 품목에 대해 `get_period_min_max` → `get_filtered_snapshots`를 호출하고, 내부에서 모든 `SnapshotRecord.scraped_at` 문자열(`"%Y-%m-%d %H:%M:%S"`)을 `NaiveDateTime::parse_from_str`로 매 프레임 재파싱합니다. `ctx.request_repaint_after(500ms)` 및 사용자 인터랙션마다 수만 건의 문자열 파싱이 반복될 수 있습니다.
- **권장 수정**: 스냅샷을 메모리에 적재할 때 파싱된 `timestamp: i64`를 함께 캐싱해 정수 비교만 수행하도록 개선합니다.

### 3.2 매 프레임 재계산되는 가공 재료 수익표 (우선순위: 낮음)
- **위치**: [src/gui/app.rs:3050-3076](../src/gui/app.rs#L3050-L3076)
- **현상**: `view_material_profit_calculator`가 매 프레임 `MaterialProfitCalculator::calculate`와 정렬을 다시 실행합니다.
- **권장 수정**: 시세(`latest_prices`), 커스텀 소요시간(`custom_material_durations`), 정렬 모드(`material_sort_mode`)가 변경될 때만 재계산하고 결과를 캐싱합니다.

---

## 4. 구조 및 유지보수성 개선 포인트

### 4.1 거대 단일 파일 분리 (`src/gui/app.rs`, 3,498줄)
- `MobiMarketApp` 한 파일에 상태 모델, 비동기 오케스트레이션, 4개 탭 UI, 차트 렌더링, 팝업 모달이 모두 집중되어 있습니다.
- 탭별 모듈(`market_tab.rs`, `craft_tab.rs`, `planner_tab.rs`, `material_tab.rs`)과 비동기 이벤트/상태 계층으로 분리를 권장합니다.

### 4.2 `ZZ` 접미사 및 무가치 재료 규칙 중복
- **`ZZ` 양방향 매칭**: `trim_end_matches("ZZ")` 및 `format!("{}ZZ", ...)` 로직이 [repository.rs:66-72](../src/store/repository.rs#L66-L72), [calculator/mod.rs:88-97](../src/calculator/mod.rs#L88-L97), [gui/app.rs:790-824](../src/gui/app.rs#L790-L824)에 분산되어 있습니다. 공용 정규화 헬퍼(`src/config.rs` 등)로 통합하는 것이 안전합니다.
- **무가치 재료 판별**: `is_zero_cost_material`이 Rust([src/config.rs:546-548](../src/config.rs#L546-L548))와 MCP Python 서버([plugins/mobimarket/server.py:51-56](../plugins/mobimarket/server.py#L51-L56))에 각각 구현되어 있어, 정책 변경 시 동기화 누락 위험이 있습니다.
