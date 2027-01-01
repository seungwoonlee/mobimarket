use crate::calculator::{
    AllRecipeComparisonRow, CraftCalculationResult, CraftCalculator, MaterialProfitCalculator,
    MaterialProfitRow,
};
use crate::cli::models::{
    craft_reason_label, find_currency_amount, AlteringWorksResponse, MarketPriceDetail, MarketRow,
    OwnedItem,
};
use crate::cli::CliClient;
use crate::collector::Collector;
use crate::config::{
    alt_zz_name, format_number, format_signed_number, get_equipment_slot, is_job_equipment,
    normalize_search_text, strip_zz_suffix, EquipmentSlot, APP_VERSION, GROUP_BAGS, GROUP_BOXES,
    GROUP_HIGH_VALUE, GROUP_MAGIC_STONES, GROUP_SOUL_STONES,
};
use crate::store::{Database, RecipeRecord, SnapshotRecord};
use eframe::egui::{self, Color32, RichText, Stroke};
use egui_plot::{Legend, Line, Plot, PlotPoints};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CraftViewMode {
    SingleDetail,
    AllItemsCompare,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AllCraftSortMode {
    BuyAdvantage,   // 재료 팔아 완제품 구매 유리순
    CraftAdvantage, // 보유 재료 직접 제작 유리순
    SellSurplus,    // 매각 잉여금순
}

struct RefreshPayload {
    cli_connected: bool,
    game_running: bool,
    character_info: Option<String>,
    job_name: Option<String>,
    owned_items: Option<Vec<OwnedItem>>,
    monitored_items: Option<Vec<String>>,
    recipes: Option<Vec<RecipeRecord>>,
    snapshots_grouped: Option<HashMap<String, Vec<SnapshotRecord>>>,
    favorites: Option<HashSet<String>>,
    favorites_seq: u64,
    from_retry_popup: bool,
    craft_status_cache: Option<HashMap<String, (bool, Option<String>)>>,
    altering_works: Option<AlteringWorksResponse>,
    deca_balance: Option<i64>,
    spirit_wing_balance: Option<i64>,
}

enum AppAsyncEvent {
    RefreshCompleted(RefreshPayload),
    /// Refresh 태스크가 패닉·취소 등으로 비정상 중단되었을 때 기존 연결 상태를 유지한 채 잠금만 해제
    RefreshAborted {
        from_retry_popup: bool,
    },
    SearchCompleted {
        seq: u64,
        keyword: String,
        rows: Vec<MarketRow>,
        error: Option<String>,
    },
    CalcCompleted {
        seq: u64,
        result: Option<CraftCalculationResult>,
    },
    AllCalcCompleted {
        seq: u64,
        rows: Vec<AllRecipeComparisonRow>,
    },
    MonitoredMutated {
        select_item: Option<String>,
    },
    PriceDetailCompleted {
        seq: u64,
        item_name: String,
        result: Result<MarketPriceDetail, String>,
    },
    SyncGameFavoritesCompleted {
        added_count: usize,
        total_remote: usize,
        fav_added: bool,
        error: Option<String>,
    },
    SharedMarketSynced {
        recipes_added: usize,
        snapshots_added: usize,
        error: Option<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MainTab {
    MarketPrices,
    CraftCalculator,
    TimingAnalysis,
    MaterialProfit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MaterialSortMode {
    Secondary, // 자체 가공 순익순 (기본)
    Primary,   // 직구매 순익순
    Hourly,    // 시간당 시급순
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ItemGroup {
    Favorites,
    All,
    HighValue,
    Materials,
    MagicStones,
    SoulStones,
    Boxes,
    Bags,
    Remnant,
    Frost,
    Abyss,
    SevereCold,
    MyJob,
}

impl ItemGroup {
    pub fn label(&self) -> &'static str {
        match self {
            ItemGroup::Favorites => "⭐ 찜 목록",
            ItemGroup::All => "전체",
            ItemGroup::HighValue => "고가템",
            ItemGroup::Materials => "재료",
            ItemGroup::MagicStones => "마력석",
            ItemGroup::SoulStones => "영혼석",
            ItemGroup::Boxes => "상자류",
            ItemGroup::Bags => "컬렉션",
            ItemGroup::Remnant => "잔영",
            ItemGroup::Frost => "서리",
            ItemGroup::Abyss => "해연",
            ItemGroup::SevereCold => "혹한",
            ItemGroup::MyJob => "내 직업 장비",
        }
    }
}

pub struct MobiMarketApp {
    cli: Arc<CliClient>,
    db: Database,
    collector: Collector,

    // 네비게이션 상태
    active_tab: MainTab,

    // 자동 수집 주기 슬라이더 (분 단위, 기본 10분)
    interval_minutes: u32,

    // 게임 상태 캐시
    cli_connected: bool,
    character_info: String,
    job_name: String,
    owned_items_cache: Vec<OwnedItem>,

    // [시세 탭 상태]
    selected_group: ItemGroup,
    selected_item: String,
    monitored_items: Vec<String>,
    latest_prices: HashMap<String, i64>,
    snapshots_cache: HashMap<String, Vec<SnapshotRecord>>,
    snapshots_ts_cache: HashMap<String, Vec<Option<f64>>>,
    period_days: u32, // 조회 기간 슬라이더 (기본 7일, 0은 전체)

    // 거래소 전체 실시간 검색 기능
    market_search_keyword: String,
    market_search_results: Vec<MarketRow>,
    is_searching_market: bool,
    search_error_msg: Option<String>,

    // [제작 계산기 탭 상태]
    craft_view_mode: CraftViewMode,
    all_craft_sort_mode: AllCraftSortMode,
    all_recipes_comparison: Vec<AllRecipeComparisonRow>,
    all_compare_seq: u64,
    is_calculating_all: bool,
    job_only_filter: bool,
    craft_grade_filter: String, // "전체", "해연", "잔영"
    craft_slot_filter: Option<EquipmentSlot>, // None(전체), Weapon(무기), Armor(방어구), Accessory(장신구)
    craft_search_query: String,
    selected_recipe: Option<RecipeRecord>,
    craft_quantity: i32,
    craft_consider_success: bool, // 성공률 감안 기대값 (기본 ON)
    craft_consider_critical: bool, // 대성공 감안 기대값 (기본 OFF)
    cost_calculation: Option<CraftCalculationResult>,

    // 레시피 목록 캐시
    all_recipes: Vec<RecipeRecord>,

    // AI 커넥터 안내 팝업 상태
    show_ai_connector_popup: bool,
    has_shown_ai_connector_popup: bool,
    ai_connector_retry_failed: bool,

    // [찜(즐겨찾기) 캐시]
    favorites: HashSet<String>,
    favorites_seq: u64,

    // [가공 제작재료 데카벌이 계산기 상태]
    material_batch_count: i32,
    custom_material_durations: HashMap<String, u32>,
    material_sort_mode: MaterialSortMode,
    selected_material_name: Option<String>,
    material_profit_cache: Vec<MaterialProfitRow>,
    material_profit_dirty: bool,

    // [v1.3.0 신규 CLI 연동 상태]
    craft_status_cache: HashMap<String, (bool, Option<String>)>,
    last_craft_status_fetch_at: Option<std::time::Instant>,
    altering_works: Option<AlteringWorksResponse>,
    deca_balance: Option<i64>,
    spirit_wing_balance: Option<i64>,
    price_detail_item: String,
    price_detail_result: Option<MarketPriceDetail>,
    price_detail_error: Option<String>,
    is_loading_price_detail: bool,
    price_detail_seq: u64,
    last_price_detail_fetch_at: Option<std::time::Instant>,
    is_syncing_game_favorites: bool,
    game_favorites_sync_msg: Option<String>,

    // 레시피 및 가공 재료 캐시 (프레임 렌더링 성능 최적화)
    recipe_materials_cache: Vec<String>,

    // 마지막 갱신 틱 카운터 및 비동기 채널/시퀀스
    last_refresh_tick: std::time::Instant,
    egui_ctx: egui::Context,
    tx: Sender<AppAsyncEvent>,
    rx: Receiver<AppAsyncEvent>,
    refresh_gate: RefreshGate,
    is_retrying_connector: bool,
    is_syncing_shared: bool,
    shared_sync_msg: Option<String>,
    last_seen_collection_epoch: u64,
    search_seq: u64,
    calc_seq: u64,
}

/// 갱신은 한 번에 하나만 실행하고, 실행 중 들어온 요청은 1건으로 합쳐 끝난 뒤 다시 실행한다
#[derive(Default)]
struct RefreshGate {
    running: bool,
    pending: Option<bool>, // from_retry_popup
}

impl RefreshGate {
    fn begin(&mut self, from_retry_popup: bool) -> bool {
        if self.running {
            self.pending = Some(self.pending.unwrap_or(false) || from_retry_popup);
            return false;
        }
        self.running = true;
        true
    }

    fn finish(&mut self) -> Option<bool> {
        self.running = false;
        self.pending.take()
    }
}

/// 비동기 Refresh 태스크가 패닉·취소·조기 반환되어도 RefreshGate가 영구 잠금되지 않도록 보장하는 RAII 가드
struct RefreshTaskGuard {
    tx: Sender<AppAsyncEvent>,
    ctx: egui::Context,
    from_retry_popup: bool,
    completed: bool,
}

impl Drop for RefreshTaskGuard {
    fn drop(&mut self) {
        if !self.completed {
            let _ = self.tx.send(AppAsyncEvent::RefreshAborted {
                from_retry_popup: self.from_retry_popup,
            });
            self.ctx.request_repaint();
        }
    }
}

impl MobiMarketApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        cli: Arc<CliClient>,
        db: Database,
        collector: Collector,
    ) -> Self {
        setup_custom_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        let (tx, rx) = mpsc::channel();
        let initial_epoch = collector.collection_epoch.load(Ordering::Acquire);

        let mut app = Self {
            cli,
            db,
            collector,
            active_tab: MainTab::MarketPrices,
            interval_minutes: 10, // 기본 10분
            cli_connected: false,
            character_info: "확인 중...".to_string(),
            job_name: "미연동".to_string(),
            owned_items_cache: Vec::new(),
            selected_group: ItemGroup::All,
            selected_item: "마력 깃든 용비늘".to_string(),
            monitored_items: Vec::new(),
            latest_prices: HashMap::new(),
            snapshots_cache: HashMap::new(),
            snapshots_ts_cache: HashMap::new(),
            period_days: 7, // 기본 7일 조회
            market_search_keyword: String::new(),
            market_search_results: Vec::new(),
            is_searching_market: false,
            search_error_msg: None,
            craft_view_mode: CraftViewMode::SingleDetail,
            all_craft_sort_mode: AllCraftSortMode::BuyAdvantage,
            all_recipes_comparison: Vec::new(),
            all_compare_seq: 0,
            is_calculating_all: false,
            job_only_filter: true,
            craft_grade_filter: "전체".to_string(),
            craft_slot_filter: None,
            craft_search_query: String::new(),
            selected_recipe: None,
            craft_quantity: 1,
            craft_consider_success: true, // 사용자 요청: 성공률 감안 기본 ON
            craft_consider_critical: false, // 사용자 요청: 대성공 감안 기본 OFF
            cost_calculation: None,
            all_recipes: Vec::new(),
            favorites: HashSet::new(),
            favorites_seq: 0,
            material_batch_count: 100,
            custom_material_durations: HashMap::new(),
            material_sort_mode: MaterialSortMode::Secondary,
            selected_material_name: None,
            material_profit_cache: Vec::new(),
            material_profit_dirty: true,
            craft_status_cache: HashMap::new(),
            last_craft_status_fetch_at: None,
            altering_works: None,
            deca_balance: None,
            spirit_wing_balance: None,
            price_detail_item: String::new(),
            price_detail_result: None,
            price_detail_error: None,
            is_loading_price_detail: false,
            price_detail_seq: 0,
            last_price_detail_fetch_at: None,
            is_syncing_game_favorites: false,
            game_favorites_sync_msg: None,
            recipe_materials_cache: crate::config::GROUP_MATERIALS.iter().map(|s| s.to_string()).collect(),
            show_ai_connector_popup: false,
            has_shown_ai_connector_popup: false,
            ai_connector_retry_failed: false,
            last_refresh_tick: std::time::Instant::now(),
            egui_ctx: cc.egui_ctx.clone(),
            tx,
            rx,
            refresh_gate: RefreshGate::default(),
            is_retrying_connector: false,
            is_syncing_shared: false,
            shared_sync_msg: None,
            last_seen_collection_epoch: initial_epoch,
            search_seq: 0,
            calc_seq: 0,
        };

        app.trigger_refresh(false);
        app
    }

    /// 비동기 채널 이벤트 수신 및 UI 상태 반영 (메인 스레드 블로킹 없음)
    fn poll_async_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppAsyncEvent::RefreshAborted { from_retry_popup } => {
                    let queued_refresh = self.refresh_gate.finish();
                    if from_retry_popup {
                        self.is_retrying_connector = false;
                        if self.show_ai_connector_popup {
                            self.ai_connector_retry_failed = true;
                        }
                    }
                    if let Some(next_from_retry) = queued_refresh {
                        self.trigger_refresh(next_from_retry);
                    }
                }
                AppAsyncEvent::RefreshCompleted(payload) => {
                    let queued_refresh = self.refresh_gate.finish();
                    self.cli_connected = payload.cli_connected;

                    if !self.cli_connected {
                        if payload.game_running && !self.has_shown_ai_connector_popup {
                            self.show_ai_connector_popup = true;
                            self.has_shown_ai_connector_popup = true;
                        }
                        if payload.from_retry_popup && self.show_ai_connector_popup {
                            self.is_retrying_connector = false;
                            self.ai_connector_retry_failed = true;
                        } else if payload.from_retry_popup {
                            self.is_retrying_connector = false;
                        }
                    } else {
                        self.show_ai_connector_popup = false;
                        self.ai_connector_retry_failed = false;
                        self.is_retrying_connector = false;
                        if let Some(info) = payload.character_info {
                            self.character_info = info;
                        }
                        if let Some(job) = payload.job_name {
                            self.job_name = job;
                        }
                        if let Some(items) = payload.owned_items {
                            self.owned_items_cache = items;
                        }
                    }

                    if let Some(items) = payload.monitored_items {
                        self.monitored_items = items;
                        if !self.has_monitored_item(&self.selected_item)
                            && !self.monitored_items.is_empty()
                        {
                            self.selected_item = self.monitored_items[0].clone();
                        }
                    }

                    if let Some(recipes) = payload.recipes {
                        self.all_recipes = recipes;
                        if self.selected_recipe.is_none() && !self.all_recipes.is_empty() {
                            let job = self.job_name.clone();
                            if let Some(job_rec) = self
                                .all_recipes
                                .iter()
                                .find(|r| is_job_equipment(&job, &r.display_name))
                            {
                                self.selected_recipe = Some(job_rec.clone());
                            } else {
                                self.selected_recipe = Some(self.all_recipes[0].clone());
                            }
                        }

                        // 레시피 하위 재료 + 가공 재료 캐시 갱신 (레시피 갱신 시에만 수행)
                        let mut mat_set = HashSet::new();
                        for r in &self.all_recipes {
                            if let Ok(ings) =
                                serde_json::from_str::<Vec<crate::cli::CraftIngredient>>(&r.ingredients_json)
                            {
                                for ing in ings {
                                    mat_set.insert(ing.display_name);
                                }
                            }
                        }
                        for def in crate::config::MATERIAL_RECIPES {
                            mat_set.insert(def.name.to_string());
                            mat_set.insert(def.primary_ingredient.0.to_string());
                            if let Some(sec) = def.secondary_ingredient {
                                mat_set.insert(sec.0.to_string());
                            }
                        }
                        for &gm in crate::config::GROUP_MATERIALS {
                            mat_set.insert(gm.to_string());
                        }
                        let mut mat_list: Vec<String> = mat_set.into_iter().collect();
                        mat_list.sort();
                        self.recipe_materials_cache = mat_list;
                    }

                    // 일괄 스냅샷 매핑 (시세는 ZZ 양방향 인덱싱, 스냅샷/타임스탬프는 base_name 키 단일 저장)
                    if let Some(grouped) = payload.snapshots_grouped {
                        self.latest_prices.clear();
                        self.snapshots_cache.clear();
                        self.snapshots_ts_cache.clear();
                        for (base_name, snaps) in grouped {
                            if let Some(last) = snaps.last() {
                                let alt = alt_zz_name(&base_name);
                                self.latest_prices.insert(base_name.clone(), last.min_unit_price);
                                self.latest_prices.insert(alt, last.min_unit_price);
                                let parsed_ts: Vec<Option<f64>> = snaps
                                    .iter()
                                    .map(|s| {
                                        chrono::NaiveDateTime::parse_from_str(
                                            &s.scraped_at,
                                            "%Y-%m-%d %H:%M:%S",
                                        )
                                        .ok()
                                        .map(|dt| dt.and_utc().timestamp() as f64)
                                    })
                                    .collect();
                                self.snapshots_ts_cache.insert(base_name.clone(), parsed_ts);
                                self.snapshots_cache.insert(base_name, snaps);
                            }
                        }
                        self.material_profit_dirty = true;
                    }

                    if let Some(favs) = payload.favorites {
                        if payload.favorites_seq == self.favorites_seq {
                            self.favorites = favs;
                        }
                    }

                    if let Some(status_map) = payload.craft_status_cache {
                        self.craft_status_cache = status_map;
                        self.last_craft_status_fetch_at = Some(std::time::Instant::now());
                    }
                    if let Some(works) = payload.altering_works {
                        self.altering_works = Some(works);
                    }
                    if let Some(deca) = payload.deca_balance {
                        self.deca_balance = Some(deca);
                    }
                    if let Some(wings) = payload.spirit_wing_balance {
                        self.spirit_wing_balance = Some(wings);
                    }

                    self.recalculate_cost();
                    self.recalculate_all_recipes();

                    if let Some(from_retry_popup) = queued_refresh {
                        self.trigger_refresh(from_retry_popup);
                    }
                }
                AppAsyncEvent::SearchCompleted {
                    seq,
                    keyword,
                    rows,
                    error,
                } => {
                    if seq != self.search_seq {
                        continue;
                    }
                    self.is_searching_market = false;
                    if let Some(err_msg) = error {
                        self.search_error_msg = Some(if rows.is_empty() {
                            format!("실시간 검색 오류 ({}) — 로컬 결과 없음", err_msg)
                        } else {
                            format!("실시간 검색 오류 ({}) — 로컬 캐시 결과만 표시 중", err_msg)
                        });
                    } else if rows.is_empty() {
                        self.search_error_msg =
                            Some(format!("'{}' 검색 결과가 없습니다. (띄어쓰기 무시)", keyword));
                    } else {
                        self.search_error_msg = None;
                    }
                    self.market_search_results = rows;
                }
                AppAsyncEvent::CalcCompleted { seq, result } => {
                    if seq == self.calc_seq {
                        self.cost_calculation = result;
                    }
                }
                AppAsyncEvent::AllCalcCompleted { seq, rows } => {
                    if seq == self.all_compare_seq {
                        self.is_calculating_all = false;
                        self.all_recipes_comparison = rows;
                    }
                }
                AppAsyncEvent::MonitoredMutated { select_item } => {
                    if let Some(item) = select_item {
                        self.selected_item = item;
                    }
                    self.trigger_refresh(false);
                }
                AppAsyncEvent::PriceDetailCompleted {
                    seq,
                    item_name,
                    result,
                } => {
                    if seq != self.price_detail_seq {
                        continue;
                    }
                    self.is_loading_price_detail = false;
                    self.price_detail_item = item_name;
                    match result {
                        Ok(detail) => {
                            self.price_detail_result = Some(detail);
                            self.price_detail_error = None;
                        }
                        Err(e) => {
                            self.price_detail_result = None;
                            self.price_detail_error = Some(e);
                        }
                    }
                }
                AppAsyncEvent::SyncGameFavoritesCompleted {
                    added_count,
                    total_remote,
                    fav_added,
                    error,
                } => {
                    self.is_syncing_game_favorites = false;
                    if let Some(e) = error {
                        self.game_favorites_sync_msg = Some(if fav_added {
                            format!("찜 {}건 추가됨 (모니터링 등록 일부 실패: {})", added_count, e)
                        } else {
                            format!("동기화 실패: {}", e)
                        });
                        if fav_added {
                            self.trigger_refresh(false);
                        }
                    } else if total_remote == 0 {
                        self.game_favorites_sync_msg =
                            Some("인게임 마켓 즐겨찾기가 비어 있습니다.".to_string());
                    } else if added_count == 0 {
                        self.game_favorites_sync_msg = Some(format!(
                            "이미 모두 동기화됨 (인게임 {}건 확인)",
                            total_remote
                        ));
                    } else {
                        self.game_favorites_sync_msg = Some(format!(
                            "인게임 즐겨찾기 {}건 새로 추가됨 (총 {}건 확인)",
                            added_count, total_remote
                        ));
                        self.trigger_refresh(false);
                    }
                }
                AppAsyncEvent::SharedMarketSynced {
                    recipes_added,
                    snapshots_added,
                    error,
                } => {
                    self.is_syncing_shared = false;
                    if let Some(e) = error {
                        self.shared_sync_msg = Some(format!("공유 시세 실패: {}", e));
                    } else if recipes_added == 0 && snapshots_added == 0 {
                        self.shared_sync_msg =
                            Some("공유 시세가 이미 최신 상태입니다.".to_string());
                    } else {
                        self.shared_sync_msg = Some(format!(
                            "공유 시세 반영: 시세 +{}건, 레시피 +{}건",
                            snapshots_added, recipes_added
                        ));
                        self.trigger_refresh(false);
                    }
                }
            }
        }
    }

    /// 원격 정적 JSON(GitHub Pages)에서 공유 시세를 내려받아 로컬 DB에 병합한다.
    fn trigger_shared_market_sync(&mut self) {
        if self.is_syncing_shared {
            return;
        }
        self.is_syncing_shared = true;
        self.shared_sync_msg = Some("공유 시세를 내려받는 중...".to_string());
        let db = self.db.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        let url = crate::config::get_shared_market_url();

        tokio::spawn(async move {
            let result = async {
                let json = crate::store::shared_sync::fetch_shared_market_json(&url).await?;
                db.merge_shared_json(&json)
                    .await
                    .map_err(|e| format!("DB 병합 실패: {}", e))
            }
            .await;

            match result {
                Ok((recipes_added, snapshots_added)) => {
                    let _ = tx.send(AppAsyncEvent::SharedMarketSynced {
                        recipes_added,
                        snapshots_added,
                        error: None,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppAsyncEvent::SharedMarketSynced {
                        recipes_added: 0,
                        snapshots_added: 0,
                        error: Some(e),
                    });
                }
            }
            ctx.request_repaint();
        });
    }

    /// 비동기 데이터 갱신 트리거 (UI 스레드 블로킹 제거, N+1 DB 쿼리 제거, RAII 잠금 보호)
    pub fn trigger_refresh(&mut self, from_retry_popup: bool) {
        if !self.refresh_gate.begin(from_retry_popup) {
            return;
        }

        let cli = self.cli.clone();
        let db = self.db.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        let favorites_seq = self.favorites_seq;
        let should_fetch_craft_status = self
            .last_craft_status_fetch_at
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(60));

        tokio::spawn(async move {
            let mut guard = RefreshTaskGuard {
                tx: tx.clone(),
                ctx: ctx.clone(),
                from_retry_popup,
                completed: false,
            };

            let cli_connected = match cli.check_status().await {
                Ok(st) => st.pipe == "connected",
                Err(_) => false,
            };

            let game_running = if !cli_connected {
                tokio::task::spawn_blocking(crate::cli::client::is_game_process_running)
                    .await
                    .unwrap_or(false)
            } else {
                true
            };

            let mut character_info: Option<String> = None;
            let mut job_name: Option<String> = None;
            let mut owned_items = None;
            let mut craft_status_cache: Option<HashMap<String, (bool, Option<String>)>> = None;
            let mut altering_works: Option<AlteringWorksResponse> = None;
            let mut deca_balance: Option<i64> = None;
            let mut spirit_wing_balance: Option<i64> = None;

            if cli_connected {
                if let Ok(info) = cli.get_my_info().await {
                    let realm = info.realm_name.unwrap_or_else(|| "서버".to_string());
                    let lvl = info.level.unwrap_or(0);
                    job_name = Some(info.job_name.unwrap_or_else(|| "전투직업".to_string()));
                    character_info = Some(format!("{} (Lv.{})", realm, lvl));
                }
                if let Ok(items) = cli.get_items().await {
                    owned_items = Some(items);
                }
                if let Ok(currencies) = cli.get_currencies().await {
                    deca_balance = find_currency_amount(&currencies, "데카");
                    spirit_wing_balance = find_currency_amount(&currencies, "정령의 날개");
                }
                if let Ok(works) = cli.get_altering_works().await {
                    altering_works = Some(works);
                }
                if should_fetch_craft_status {
                    if let Ok(craft_data) = cli.get_craftable_items().await {
                        let mut status_map: HashMap<String, (bool, Option<String>)> = HashMap::new();
                        for item in craft_data.items {
                            let key = strip_zz_suffix(&item.display_name).to_string();
                            // 동일 품목 복수 Variant 존재 시 craftable == true 상태를 우선 보존
                            status_map
                                .entry(key)
                                .and_modify(|existing| {
                                    if !existing.0 && item.craftable {
                                        *existing = (true, None);
                                    }
                                })
                                .or_insert((item.craftable, item.reason));
                        }
                        craft_status_cache = Some(status_map);
                    }
                }
            }

            let monitored_items = db.get_monitored_items().await.ok();
            let recipes = db.get_recipes(None).await.ok();
            let snapshots_grouped = db.get_all_snapshots_grouped(5000).await.ok();
            let favorites = db.get_all_favorites().await.ok();

            guard.completed = true;
            let _ = tx.send(AppAsyncEvent::RefreshCompleted(RefreshPayload {
                cli_connected,
                game_running,
                character_info,
                job_name,
                owned_items,
                monitored_items,
                recipes,
                snapshots_grouped,
                favorites,
                favorites_seq,
                from_retry_popup,
                craft_status_cache,
                altering_works,
                deca_balance,
                spirit_wing_balance,
            }));
            ctx.request_repaint();
        });
    }

    /// 현재 선택 품목의 상세 호가 3단계 & 최근 평균 거래가 조회 (1초당 1회 rate limit 보호)
    pub fn fetch_price_detail(&mut self, item_name: &str) {
        if !self.cli_connected {
            self.price_detail_error = Some("게임 AI 커넥터가 연결되어 있지 않습니다.".to_string());
            return;
        }
        if let Some(last) = self.last_price_detail_fetch_at {
            if last.elapsed() < std::time::Duration::from_millis(1100) {
                self.price_detail_error =
                    Some("호가 조회는 1초당 1회만 가능합니다. 잠시 후 다시 시도해 주세요.".to_string());
                return;
            }
        }

        self.price_detail_seq = self.price_detail_seq.wrapping_add(1);
        let seq = self.price_detail_seq;
        let name = item_name.to_string();
        self.price_detail_item = name.clone();
        self.is_loading_price_detail = true;
        self.price_detail_error = None;
        self.last_price_detail_fetch_at = Some(std::time::Instant::now());

        let cli = self.cli.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();

        tokio::spawn(async move {
            let result = cli.get_market_price_detail(&name, None, None, None).await;
            let _ = tx.send(AppAsyncEvent::PriceDetailCompleted {
                seq,
                item_name: name,
                result,
            });
            ctx.request_repaint();
        });
    }

    /// 인게임 마켓 즐겨찾기 목록을 로컬 찜 & 모니터링 목록으로 단방향 병합 동기화 (ZZ 중복 방지)
    pub fn sync_game_favorites(&mut self) {
        if !self.cli_connected {
            self.game_favorites_sync_msg =
                Some("게임 AI 커넥터 연결 후 동기화할 수 있습니다.".to_string());
            return;
        }
        if self.is_syncing_game_favorites {
            return;
        }

        self.is_syncing_game_favorites = true;
        self.game_favorites_sync_msg = Some("인게임 즐겨찾기 확인 중...".to_string());
        self.favorites_seq = self.favorites_seq.wrapping_add(1);

        let cli = self.cli.clone();
        let db = self.db.clone();
        let existing_favs = self.favorites.clone();
        let existing_mon: HashSet<String> = self
            .monitored_items
            .iter()
            .map(|m| strip_zz_suffix(m).to_string())
            .collect();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();

        tokio::spawn(async move {
            match cli.get_market_favorites().await {
                Ok(res) => {
                    let total_remote = res.rows.len();
                    let mut to_add_favs = Vec::new();
                    let mut to_add_mon = Vec::new();
                    let mut seen_add = HashSet::new();

                    for row in res.rows {
                        let name = row.display_name;
                        let alt = alt_zz_name(&name);
                        let norm = strip_zz_suffix(&name).to_string();
                        if !existing_favs.contains(&name)
                            && !existing_favs.contains(&alt)
                            && seen_add.insert(norm.clone())
                        {
                            to_add_favs.push(name.clone());
                            if !existing_mon.contains(&norm) {
                                to_add_mon.push((name, "사용자 추가".to_string()));
                            }
                        }
                    }

                    let added_count = to_add_favs.len();
                    let mut fav_added = false;
                    let mut err = None;
                    if let Err(e) = db.add_favorites_batch(to_add_favs).await {
                        err = Some(e.to_string());
                    } else {
                        fav_added = added_count > 0;
                        if let Err(e) = db.add_monitored_items_batch(to_add_mon).await {
                            err = Some(e.to_string());
                        }
                    }

                    let _ = tx.send(AppAsyncEvent::SyncGameFavoritesCompleted {
                        added_count,
                        total_remote,
                        fav_added,
                        error: err,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppAsyncEvent::SyncGameFavoritesCompleted {
                        added_count: 0,
                        total_remote: 0,
                        fav_added: false,
                        error: Some(e),
                    });
                }
            }
            ctx.request_repaint();
        });
    }

    /// 거래소 전체 실시간 검색 비동기 실행 (띄어쓰기 무시 + 로컬 캐시 하이브리드 통합 검색)
    pub fn search_market_online(&mut self) {
        let kw = self.market_search_keyword.trim().to_string();
        if kw.is_empty() {
            return;
        }

        self.search_seq = self.search_seq.wrapping_add(1);
        let seq = self.search_seq;
        self.is_searching_market = true;
        self.search_error_msg = None;

        let cli = self.cli.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        let norm_kw = normalize_search_text(&kw);

        let mut local_candidates: Vec<String> = Vec::new();
        for def in crate::config::MATERIAL_RECIPES {
            if normalize_search_text(def.name).contains(&norm_kw)
                && !local_candidates.contains(&def.name.to_string())
            {
                local_candidates.push(def.name.to_string());
            }
        }
        for r in &self.all_recipes {
            if normalize_search_text(&r.display_name).contains(&norm_kw)
                && !local_candidates.contains(&r.display_name)
            {
                local_candidates.push(r.display_name.clone());
            }
        }
        for m in &self.monitored_items {
            if normalize_search_text(m).contains(&norm_kw) && !local_candidates.contains(m) {
                local_candidates.push(m.clone());
            }
        }
        for d in crate::config::DEFAULT_MONITORED_NAMES {
            if normalize_search_text(d).contains(&norm_kw)
                && !local_candidates.contains(&d.to_string())
            {
                local_candidates.push(d.to_string());
            }
        }

        let mut query_names = vec![kw.clone()];
        let no_space_kw = kw.replace(' ', "");
        if no_space_kw != kw && !no_space_kw.is_empty() {
            query_names.push(no_space_kw);
        }
        for c in local_candidates.iter().take(5) {
            if !query_names.contains(c) {
                query_names.push(c.clone());
            }
        }

        let latest_prices_snap = self.latest_prices.clone();
        let favorites_snap = self.favorites.clone();

        tokio::spawn(async move {
            let mut final_rows: Vec<MarketRow> = Vec::new();
            let mut seen_names: HashSet<String> = HashSet::new();
            let mut search_error: Option<String> = None;

            match cli.get_market_prices(&query_names).await {
                Ok(res) => {
                    if let Some(results) = res.results {
                        for q in results {
                            for r in q.rows {
                                let key = strip_zz_suffix(&r.display_name).to_string();
                                if seen_names.insert(key) {
                                    final_rows.push(r);
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    search_error = Some(e);
                }
            }

            for loc_name in local_candidates {
                let key = strip_zz_suffix(&loc_name).to_string();
                if seen_names.insert(key) {
                    let cached_price = latest_prices_snap
                        .get(&loc_name)
                        .or_else(|| latest_prices_snap.get(&alt_zz_name(&loc_name)))
                        .cloned();
                    let is_fav = favorites_snap.contains(&loc_name)
                        || favorites_snap.contains(&alt_zz_name(&loc_name));

                    final_rows.push(MarketRow {
                        display_name: loc_name,
                        rarity: None,
                        star: None,
                        season: None,
                        main_attribute_range: None,
                        favorite: Some(is_fav),
                        in_stock: cached_price.is_some(),
                        min_unit_price: cached_price,
                    });
                }
            }

            final_rows.sort_by(|a, b| {
                let na = normalize_search_text(&a.display_name);
                let nb = normalize_search_text(&b.display_name);
                let a_exact = na == norm_kw;
                let b_exact = nb == norm_kw;
                if a_exact != b_exact {
                    return b_exact.cmp(&a_exact);
                }
                na.cmp(&nb)
            });

            let _ = tx.send(AppAsyncEvent::SearchCompleted {
                seq,
                keyword: kw,
                rows: final_rows,
                error: search_error,
            });
            ctx.request_repaint();
        });
    }

    /// 모니터링 품목 포함 여부 확인 (ZZ 접미사 양방향 호환)
    fn has_monitored_item(&self, item_name: &str) -> bool {
        let target = strip_zz_suffix(item_name);
        self.monitored_items
            .iter()
            .any(|m| strip_zz_suffix(m) == target)
    }

    /// 검색 결과 등 여러 품목을 한 번에 모니터링에 배치 추가 (단일 트랜잭션, ZZ 중복 방지)
    pub fn add_items_to_monitored_batch(&mut self, item_names: &[String]) {
        let mut batch = Vec::new();
        let mut seen: HashSet<String> = self
            .monitored_items
            .iter()
            .map(|m| strip_zz_suffix(m).to_string())
            .collect();

        for name in item_names {
            let norm = strip_zz_suffix(name).to_string();
            if seen.insert(norm) {
                self.monitored_items.push(name.clone());
                batch.push((name.clone(), "사용자 추가".to_string()));
            }
        }
        if batch.is_empty() {
            return;
        }

        let db = self.db.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        tokio::spawn(async move {
            let _ = db.add_monitored_items_batch(batch).await;
            let _ = tx.send(AppAsyncEvent::MonitoredMutated { select_item: None });
            ctx.request_repaint();
        });
    }

    /// 모니터링 품목 추가 (비동기)
    pub fn add_item_to_monitored(&mut self, item_name: &str) {
        let db = self.db.clone();
        let name = item_name.to_string();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        if !self.has_monitored_item(&name) {
            self.monitored_items.push(name.clone());
        }
        self.selected_item = name.clone();

        tokio::spawn(async move {
            let _ = db.add_monitored_item(&name, Some("사용자 추가")).await;
            let _ = tx.send(AppAsyncEvent::MonitoredMutated {
                select_item: Some(name),
            });
            ctx.request_repaint();
        });
    }

    /// 모니터링 품목 제거 (비동기)
    pub fn remove_item_from_monitored(&mut self, item_name: &str) {
        let db = self.db.clone();
        let name = item_name.to_string();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        self.monitored_items.retain(|x| x != &name);

        tokio::spawn(async move {
            let _ = db.remove_monitored_item(&name).await;
            let _ = tx.send(AppAsyncEvent::MonitoredMutated { select_item: None });
            ctx.request_repaint();
        });
    }

    /// 제작비용 비동기 재계산 (요청 시퀀스로 stale 결과 방지)
    fn recalculate_cost(&mut self) {
        let recipe = match &self.selected_recipe {
            Some(r) => r.clone(),
            None => return,
        };

        self.calc_seq = self.calc_seq.wrapping_add(1);
        let seq = self.calc_seq;
        let db = self.db.clone();
        let qty = (self.craft_quantity as i64).max(1);
        let owned_items = self.owned_items_cache.clone();
        let has_live_inventory = self.cli_connected;
        let consider_success = self.craft_consider_success;
        let consider_critical = self.craft_consider_critical;
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();

        tokio::spawn(async move {
            let calc = CraftCalculator::new(db);
            let res = calc
                .calculate(
                    &recipe.display_name,
                    qty,
                    &owned_items,
                    has_live_inventory,
                    consider_success,
                    consider_critical,
                )
                .await
                .ok();
            let _ = tx.send(AppAsyncEvent::CalcCompleted { seq, result: res });
            ctx.request_repaint();
        });
    }

    /// 전품목(전체 레시피) 보유 재료 매각(90%) vs 직접 제작 기회비용 비동기 일괄 계산
    fn recalculate_all_recipes(&mut self) {
        if self.all_recipes.is_empty() {
            self.is_calculating_all = false;
            self.all_recipes_comparison.clear();
            return;
        }

        self.all_compare_seq = self.all_compare_seq.wrapping_add(1);
        let seq = self.all_compare_seq;
        self.is_calculating_all = true;

        let db = self.db.clone();
        let recipes = self.all_recipes.clone();
        let qty = (self.craft_quantity as i64).max(1);
        let owned_items = self.owned_items_cache.clone();
        let has_live_inventory = self.cli_connected;
        let consider_success = self.craft_consider_success;
        let consider_critical = self.craft_consider_critical;
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();

        tokio::spawn(async move {
            let calc = CraftCalculator::new(db);
            let rows = calc
                .evaluate_all_recipes(
                    &recipes,
                    qty,
                    &owned_items,
                    has_live_inventory,
                    consider_success,
                    consider_critical,
                )
                .await
                .unwrap_or_default();
            let _ = tx.send(AppAsyncEvent::AllCalcCompleted { seq, rows });
            ctx.request_repaint();
        });
    }

    /// 관심 장비/아이템 찜(Favorites) 여부 확인 (ZZ 접미사 양방향 대응)
    pub fn is_favorite(&self, item_name: &str) -> bool {
        self.favorites.contains(item_name) || self.favorites.contains(&alt_zz_name(item_name))
    }

    /// 관심 장비/아이템 찜(Favorites) 토글 (메모리 즉시 반영 + DB 비동기 저장, 추가 시 true / 해제 시 false 반환)
    pub fn toggle_favorite(&mut self, item_name: &str) -> bool {
        let is_fav = self.is_favorite(item_name);
        let name = item_name.to_string();
        let db = self.db.clone();
        self.favorites_seq = self.favorites_seq.wrapping_add(1);

        if is_fav {
            self.favorites.remove(&name);
            let alt = alt_zz_name(&name);
            self.favorites.remove(&alt);
            tokio::spawn(async move {
                let _ = db.remove_favorite(&name).await;
                let _ = db.remove_favorite(&alt).await;
            });
            false
        } else {
            self.favorites.insert(name.clone());
            tokio::spawn(async move {
                let _ = db.add_favorite(&name).await;
            });
            true
        }
    }

    /// 현재 선택된 그룹의 아이템 목록 반환
    fn get_group_items(&self, group: ItemGroup) -> Vec<String> {
        match group {
            ItemGroup::Favorites => {
                let mut list: Vec<String> = self.favorites.iter().cloned().collect();
                list.sort();
                list
            }
            ItemGroup::All => self.monitored_items.clone(),
            ItemGroup::HighValue => {
                let top = top_expensive_items(&self.latest_prices, 20);
                if top.is_empty() {
                    GROUP_HIGH_VALUE.iter().map(|s| s.to_string()).collect()
                } else {
                    top
                }
            }
            ItemGroup::Materials => {
                if self.recipe_materials_cache.is_empty() {
                    let mut list: Vec<String> = crate::config::GROUP_MATERIALS.iter().map(|s| s.to_string()).collect();
                    list.sort();
                    list
                } else {
                    self.recipe_materials_cache.clone()
                }
            }
            ItemGroup::MagicStones => GROUP_MAGIC_STONES.iter().map(|s| s.to_string()).collect(),
            ItemGroup::SoulStones => GROUP_SOUL_STONES.iter().map(|s| s.to_string()).collect(),
            ItemGroup::Boxes => {
                let mut items = collect_keyword_items(
                    &["패키지", "선택 상자", "모자 상자"],
                    GROUP_BOXES,
                    &self.monitored_items,
                    &self.latest_prices,
                );
                sort_items_by_price_desc(&mut items, &self.latest_prices);
                items
            }
            ItemGroup::Bags => {
                let mut items = collect_keyword_items(
                    &["컬렉션"],
                    GROUP_BAGS,
                    &self.monitored_items,
                    &self.latest_prices,
                );
                sort_items_by_price_desc(&mut items, &self.latest_prices);
                items
            }
            ItemGroup::Remnant => {
                let mut items = collect_series_items(
                    "잔영",
                    &self.job_name,
                    &self.all_recipes,
                    &self.monitored_items,
                    &self.latest_prices,
                );
                sort_items_by_price_desc(&mut items, &self.latest_prices);
                items
            }
            ItemGroup::Frost => {
                let mut items = collect_series_items(
                    "서리",
                    &self.job_name,
                    &self.all_recipes,
                    &self.monitored_items,
                    &self.latest_prices,
                );
                sort_items_by_price_desc(&mut items, &self.latest_prices);
                items
            }
            ItemGroup::Abyss => {
                let mut items = collect_series_items(
                    "해연",
                    &self.job_name,
                    &self.all_recipes,
                    &self.monitored_items,
                    &self.latest_prices,
                );
                sort_items_by_price_desc(&mut items, &self.latest_prices);
                items
            }
            ItemGroup::SevereCold => {
                let mut items = collect_series_items(
                    "혹한",
                    &self.job_name,
                    &self.all_recipes,
                    &self.monitored_items,
                    &self.latest_prices,
                );
                sort_items_by_price_desc(&mut items, &self.latest_prices);
                items
            }
            ItemGroup::MyJob => {
                let job = &self.job_name;
                self.all_recipes
                    .iter()
                    .filter(|r| is_job_equipment(job, &r.display_name))
                    .map(|r| r.display_name.clone())
                    .collect()
            }
        }
    }

    /// 캐시된 최신 가격 조회 (ZZ 양방향 호환)
    pub fn get_cached_price(&self, name: &str) -> Option<i64> {
        if let Some(p) = self.latest_prices.get(name) {
            return Some(*p);
        }
        self.latest_prices.get(&alt_zz_name(name)).copied()
    }

    /// 조회 기간(period_days)에 맞춰 필터링된 스냅샷 반환 (ZZ 양방향 호환, 0은 전체 기간)
    fn get_filtered_snapshots(&self, item_name: &str) -> &[SnapshotRecord] {
        let base_key = strip_zz_suffix(item_name);
        let Some(snaps) = self
            .snapshots_cache
            .get(base_key)
            .or_else(|| self.snapshots_cache.get(item_name))
            .or_else(|| self.snapshots_cache.get(&alt_zz_name(item_name)))
        else {
            return &[];
        };

        if self.period_days == 0 {
            return snaps;
        }

        let cutoff = chrono::Local::now().naive_local() - chrono::Duration::days(self.period_days as i64);
        snapshots_since(snaps, &cutoff.format("%Y-%m-%d %H:%M:%S").to_string())
    }

    /// 사전 파싱된 타임스탬프와 함께 차트 렌더링용 (x, y) 포인트 생성 (파싱 실패 포인트 제외)
    fn build_plot_points(&self, item_name: &str) -> PlotPoints {
        let base_key = strip_zz_suffix(item_name);
        let (key, snaps) = if let Some(s) = self.snapshots_cache.get(base_key) {
            (base_key, s)
        } else if let Some(s) = self.snapshots_cache.get(item_name) {
            (item_name, s)
        } else {
            return PlotPoints::from(Vec::new());
        };
        let ts_vec = self.snapshots_ts_cache.get(key);
        let start_idx = if self.period_days == 0 {
            0
        } else {
            let cutoff = (chrono::Local::now().naive_local()
                - chrono::Duration::days(self.period_days as i64))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
            snaps.partition_point(|s| s.scraped_at.as_str() < cutoff.as_str())
        };

        let pts: Vec<[f64; 2]> = snaps[start_idx..]
            .iter()
            .enumerate()
            .filter_map(|(offset, s)| {
                let x = ts_vec
                    .and_then(|v| v.get(start_idx + offset).copied().flatten())?;
                if x.is_finite() {
                    Some([x, s.min_unit_price as f64])
                } else {
                    None
                }
            })
            .collect();
        PlotPoints::from(pts)
    }

    /// 기간 내 (기간 최저가, 기간 최고가) 계산
    fn get_period_min_max(&self, item_name: &str) -> (Option<i64>, Option<i64>) {
        let filtered = self.get_filtered_snapshots(item_name);
        if filtered.is_empty() {
            (None, None)
        } else {
            let min_p = filtered.iter().map(|s| s.min_unit_price).min();
            let max_p = filtered.iter().map(|s| s.min_unit_price).max();
            (min_p, max_p)
        }
    }
}

/// 한글 맑은 고딕 폰트 등록 함수
fn setup_custom_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let font_path = std::path::Path::new(r"C:\Windows\Fonts\malgun.ttf");
    if font_path.exists() {
        if let Ok(font_data) = std::fs::read(font_path) {
            fonts.font_data.insert(
                "malgun".to_owned(),
                egui::FontData::from_owned(font_data),
            );

            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "malgun".to_owned());

            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "malgun".to_owned());

            ctx.set_fonts(fonts);
        }
    }
}

impl eframe::App for MobiMarketApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_async_events();

        // 백그라운드/수동 수집 완료(epoch 증가) 감지 시 즉시 UI 캐시 비동기 갱신
        let current_epoch = self.collector.collection_epoch.load(Ordering::Acquire);
        if current_epoch != self.last_seen_collection_epoch {
            self.last_seen_collection_epoch = current_epoch;
            self.trigger_refresh(false);
        }

        if self.last_refresh_tick.elapsed().as_secs() >= 2 {
            self.last_refresh_tick = std::time::Instant::now();
            let cur_interval = self.interval_minutes as u64 * 60;
            self.collector
                .interval_secs
                .store(cur_interval, Ordering::Relaxed);
        }

        // 상단 헤더 영역
        egui::TopBottomPanel::top("top_header").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(
                    RichText::new("MobiMarket")
                        .size(20.0)
                        .strong()
                        .color(Color32::from_rgb(250, 180, 40)),
                );

                // 버전명 배지 (로고 바로 우측 눈에 띄는 다크 배지)
                ui.label(
                    RichText::new(format!(" {} ", APP_VERSION))
                        .size(11.0)
                        .strong()
                        .color(Color32::from_rgb(210, 225, 245))
                        .background_color(Color32::from_rgb(45, 55, 70)),
                );

                ui.add_space(8.0);

                // CLI 연결 상태 배지를 로고 바로 옆에 배치하여 좌우 균형 및 가로 공간 극대화
                if self.cli_connected {
                    ui.label(
                        RichText::new(format!(
                            "● CLI 연동됨 ({}, {})",
                            self.character_info, self.job_name
                        ))
                        .color(Color32::from_rgb(100, 230, 120))
                        .strong(),
                    );
                } else {
                    if ui.small_button(RichText::new("[AI 커넥터 켜기 안내]").color(Color32::from_rgb(255, 210, 80))).clicked() {
                        self.show_ai_connector_popup = true;
                    }
                    ui.label(
                        RichText::new("● 게임 미실행 / CLI 미연동")
                            .color(Color32::from_rgb(250, 100, 100))
                            .strong(),
                    );
                }

                // 우측 컨트롤 영역: 콤팩트 ComboBox로 통일하여 겹침 원천 차단
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_collecting = self.collector.is_collecting.load(Ordering::Relaxed);
                    if is_collecting {
                        ui.add_enabled(
                            false,
                            egui::Button::new(
                                RichText::new("최저가 수집 중...").color(Color32::YELLOW),
                            ),
                        );
                    } else if ui
                        .button(
                            RichText::new("최저가 지금 수집")
                                .color(Color32::WHITE)
                                .strong(),
                        )
                        .clicked()
                    {
                        if !self.cli_connected {
                            self.show_ai_connector_popup = true;
                        } else {
                            self.collector.request_immediate_run();
                        }
                    }

                    let shared_tip = self
                        .shared_sync_msg
                        .as_deref()
                        .unwrap_or("GitHub Pages 공유 시세를 받아 로컬 DB에 중복 없이 병합합니다.");
                    if self.is_syncing_shared {
                        ui.add_enabled(
                            false,
                            egui::Button::new(
                                RichText::new("공유 시세 동기화 중...").color(Color32::YELLOW),
                            ),
                        )
                        .on_hover_text(shared_tip);
                    } else if ui
                        .button(RichText::new("공유 시세 받기").color(Color32::from_rgb(170, 230, 180)))
                        .on_hover_text(shared_tip)
                        .clicked()
                    {
                        self.trigger_shared_market_sync();
                    }

                    ui.separator();

                    // 남은 시간 카운트다운 (남은 분/초 명확화)
                    let rem_secs = self.collector.remaining_secs.load(Ordering::Relaxed);
                    let min = rem_secs / 60;
                    let sec = rem_secs % 60;
                    ui.label(
                        RichText::new(format!("다음 수집: {:02}분 {:02}초 후", min, sec))
                            .size(12.0)
                            .color(Color32::from_rgb(160, 200, 255)),
                    );

                    ui.separator();

                    // 자동 주기 ComboBox (슬라이더 대신 콤팩트 드롭다운)
                    let prev_val = self.interval_minutes;
                    egui::ComboBox::from_id_salt("header_interval_combo")
                        .selected_text(format!("주기: {}분", self.interval_minutes))
                        .width(76.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.interval_minutes, 1, "1분");
                            ui.selectable_value(&mut self.interval_minutes, 5, "5분");
                            ui.selectable_value(&mut self.interval_minutes, 10, "10분");
                            ui.selectable_value(&mut self.interval_minutes, 30, "30분");
                            ui.selectable_value(&mut self.interval_minutes, 60, "60분");
                        });
                    if prev_val != self.interval_minutes {
                        let new_sec = self.interval_minutes as u64 * 60;
                        self.collector
                            .interval_secs
                            .store(new_sec, Ordering::Relaxed);
                    }

                    ui.separator();

                    // 조회 기간 ComboBox (슬라이더 + 6개 버튼 대신 콤팩트 드롭다운)
                    let period_text = if self.period_days == 0 {
                        "기간: 전체".to_string()
                    } else {
                        format!("기간: {}일", self.period_days)
                    };
                    egui::ComboBox::from_id_salt("header_period_combo")
                        .selected_text(period_text)
                        .width(76.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.period_days, 1, "최근 1일");
                            ui.selectable_value(&mut self.period_days, 3, "최근 3일");
                            ui.selectable_value(&mut self.period_days, 7, "최근 7일");
                            ui.selectable_value(&mut self.period_days, 14, "최근 14일");
                            ui.selectable_value(&mut self.period_days, 30, "최근 30일");
                            ui.selectable_value(&mut self.period_days, 0, "전체 기간");
                        });
                });
            });

            ui.add_space(6.0);
            ui.separator();

            // 메인 탭바 (문자 깨짐 없는 깔끔한 텍스트 탭)
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.active_tab,
                    MainTab::MarketPrices,
                    RichText::new("  [시세] 주요 아이템 시세  ").size(15.0).strong(),
                );
                ui.selectable_value(
                    &mut self.active_tab,
                    MainTab::CraftCalculator,
                    RichText::new("  [제작] 제작 아이템 계산기  ").size(15.0).strong(),
                );
                ui.selectable_value(
                    &mut self.active_tab,
                    MainTab::TimingAnalysis,
                    RichText::new("  ⭐ [플래너] 내 찜 & 스펙업 견적  ")
                        .size(15.0)
                        .strong()
                        .color(Color32::from_rgb(255, 215, 80)),
                );
                let mat_tab_label = match self.altering_works.as_ref().map(|w| w.completed_count) {
                    Some(cnt) if cnt > 0 => format!("  💰 [데카벌이] 제작재료 (완료 {}건)  ", cnt),
                    _ => "  💰 [데카벌이] 제작재료 데카벌이  ".to_string(),
                };
                ui.selectable_value(
                    &mut self.active_tab,
                    MainTab::MaterialProfit,
                    RichText::new(mat_tab_label)
                        .size(15.0)
                        .strong()
                        .color(Color32::from_rgb(120, 230, 140)),
                );
            });
            ui.add_space(4.0);
        });

        // 메인 콘텐츠 패널
        egui::CentralPanel::default().show(ctx, |ui| match self.active_tab {
            MainTab::MarketPrices => self.view_market_prices(ui),
            MainTab::CraftCalculator => self.view_craft_calculator(ui),
            MainTab::TimingAnalysis => self.view_timing_analysis(ui),
            MainTab::MaterialProfit => self.view_material_profit_calculator(ui),
        });

        // AI 커넥터 비활성화 안내 팝업 모달
        self.render_ai_connector_popup(ctx);

        let repaint_ms = if self.refresh_gate.running
            || self.is_searching_market
            || self.is_calculating_all
            || self.is_retrying_connector
            || self.is_loading_price_detail
            || self.is_syncing_game_favorites
        {
            200
        } else {
            1000
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(repaint_ms));
    }
}

impl MobiMarketApp {
    /// AI 커넥터 비활성화 안내 팝업 모달 렌더링
    fn render_ai_connector_popup(&mut self, ctx: &egui::Context) {
        if !self.show_ai_connector_popup {
            return;
        }

        egui::Window::new("마비노기 모바일 AI 커넥터 활성화 안내")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("⚠ [AI 커넥터] 설정이 꺼져 있습니다!")
                            .size(16.0)
                            .strong()
                            .color(Color32::from_rgb(255, 190, 60)),
                    );
                });

                ui.add_space(8.0);
                ui.label(
                    RichText::new("게임 내에서 '마비노기 모바일 AI 커넥터'가 활성화되어 있어야 거래소 실시간 시세 및 내 가방/창고 아이템을 조회할 수 있습니다.")
                        .size(13.0)
                        .color(Color32::WHITE),
                );

                ui.add_space(10.0);

                egui::Frame::none()
                    .fill(Color32::from_rgb(30, 35, 45))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(60, 75, 95)))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .rounding(6.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new("▶ 게임 내 활성화 방법").strong().color(Color32::from_rgb(120, 220, 255)));
                        ui.add_space(4.0);
                        ui.label("1. 게임 화면 우측 상단 메뉴 또는 ESC 키 -> [환경설정]");
                        ui.label("2. 좌측 메뉴 [기타] 또는 [AI 제어] 탭 클릭");
                        ui.label("3. [마비노기 모바일 AI 커넥터] 스위치를 켬(ON)으로 설정");
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("※ 일주일간 미사용 시 게임에서 자동으로 비활성화되므로 다시 켜주셔야 합니다.")
                                .size(11.0)
                                .color(Color32::GRAY),
                        );
                    });

                if self.ai_connector_retry_failed {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("⚠ 아직 연결되지 않았습니다. 게임 내에서 커넥터를 ON으로 켠 후 다시 시도해 주세요.")
                            .color(Color32::LIGHT_RED)
                            .size(12.0),
                    );
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if self.is_retrying_connector {
                        ui.add_enabled(
                            false,
                            egui::Button::new(RichText::new("  연결 확인 중...  ").color(Color32::YELLOW)),
                        );
                    } else if ui.button(RichText::new("  다시 연결 시도  ").strong().color(Color32::WHITE)).clicked() {
                        self.ai_connector_retry_failed = false;
                        self.is_retrying_connector = true;
                        self.trigger_refresh(true);
                    }

                    if ui.button("  닫기  ").clicked() {
                        self.show_ai_connector_popup = false;
                        self.ai_connector_retry_failed = false;
                        self.is_retrying_connector = false;
                    }
                });
                ui.add_space(6.0);
            });
    }
}

impl MobiMarketApp {
    /// 탭 1: 주요 아이템 시세 뷰
    fn view_market_prices(&mut self, ui: &mut egui::Ui) {
        let total_height = ui.available_height();
        let total_width = ui.available_width();
        let left_panel_width = (total_width * 0.48).clamp(580.0, 720.0);

        ui.horizontal(|ui| {
            // 좌측 패널 (전체 너비의 약 50% 수준으로 대폭 확장하여 뷰 밸런스 및 품목명 가독성 확보)
            ui.vertical(|ui| {
                ui.set_width(left_panel_width);

                // 1. 그룹 선택 버튼바
                ui.label(RichText::new("품목 그룹 선택").size(12.0).color(Color32::GRAY));
                ui.horizontal_wrapped(|ui| {
                    for grp in &[
                        ItemGroup::Favorites,
                        ItemGroup::All,
                        ItemGroup::Materials,
                        ItemGroup::HighValue,
                        ItemGroup::MagicStones,
                        ItemGroup::SoulStones,
                        ItemGroup::Boxes,
                        ItemGroup::Bags,
                        ItemGroup::Remnant,
                        ItemGroup::Frost,
                        ItemGroup::Abyss,
                        ItemGroup::SevereCold,
                        ItemGroup::MyJob,
                    ] {
                        if ui
                            .selectable_label(self.selected_group == *grp, grp.label())
                            .clicked()
                        {
                            self.selected_group = *grp;
                            let items = self.get_group_items(*grp);
                            if let Some(first) = items.first() {
                                self.selected_item = first.clone();
                            }
                        }
                    }
                });

                ui.add_space(6.0);
                ui.separator();

                // 3. 거래소 전체 실시간 검색창
                ui.label(
                    RichText::new("거래소 전체 아이템 검색 & 모니터링 추가")
                        .size(12.0)
                        .strong()
                        .color(Color32::from_rgb(120, 220, 255)),
                );

                ui.horizontal(|ui| {
                    let text_edit = ui.text_edit_singleline(&mut self.market_search_keyword);
                    if text_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        self.search_market_online();
                    }
                    if self.is_searching_market {
                        ui.add_enabled(false, egui::Button::new("검색 중..."));
                    } else if ui.button("검색").clicked() {
                        self.search_market_online();
                    }
                });

                // 검색 결과가 있는 경우 표시
                if !self.market_search_results.is_empty() {
                    let unmonitored_names: Vec<String> = self
                        .market_search_results
                        .iter()
                        .filter(|r| !self.has_monitored_item(&r.display_name))
                        .map(|r| r.display_name.clone())
                        .collect();
                    let mut do_add_all_monitored = false;

                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "검색 결과: {}건",
                                    self.market_search_results.len()
                                ))
                                .size(11.0)
                                .color(Color32::YELLOW),
                            );
                            if !unmonitored_names.is_empty()
                                && ui
                                    .small_button(format!(
                                        "+ 전체 모니터링 추가 ({}건)",
                                        unmonitored_names.len()
                                    ))
                                    .clicked()
                            {
                                do_add_all_monitored = true;
                            }
                            if ui.small_button("닫기").clicked() {
                                self.market_search_results.clear();
                            }
                        });

                        let scroll_target_h =
                            ((self.market_search_results.len() as f32) * 26.0 + 12.0)
                                .clamp(100.0, 260.0);
                        egui::ScrollArea::vertical()
                            .id_salt("market_search_results_scroll")
                            .drag_to_scroll(false)
                            .auto_shrink([false, false])
                            .min_scrolled_height(scroll_target_h)
                            .max_height(260.0)
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                            )
                            .show(ui, |ui| {
                                let mut item_to_add_monitored: Option<String> = None;
                                let mut item_to_toggle_fav_from_search: Option<String> = None;

                                for row in &self.market_search_results {
                                    let is_monitored = self.has_monitored_item(&row.display_name);
                                    let is_fav = self.is_favorite(&row.display_name);
                                    let price_text = if let Some(p) = row.min_unit_price {
                                        format!("{} 데카", format_number(p))
                                    } else {
                                        "품절".to_string()
                                    };

                                    ui.horizontal(|ui| {
                                        // 1. 좌측 원클릭 찜 토글 아이콘
                                        let (fav_icon, fav_color) = if is_fav {
                                            ("★", Color32::from_rgb(255, 215, 0))
                                        } else {
                                            ("☆", Color32::from_rgb(120, 130, 145))
                                        };
                                        if ui.selectable_label(false, RichText::new(fav_icon).color(fav_color))
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(if is_fav { "찜 해제" } else { "⭐ 찜 목록에 추가 (자동 모니터링)" })
                                            .clicked()
                                        {
                                            item_to_toggle_fav_from_search = Some(row.display_name.clone());
                                        }

                                        // 2. 품목명 & 최저가
                                        ui.label(RichText::new(&row.display_name).size(12.0).strong());
                                        ui.label(
                                            RichText::new(price_text)
                                                .size(11.0)
                                                .color(Color32::from_rgb(250, 190, 80)),
                                        );

                                        // 3. 우측 액션 버튼들
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                // 모니터링 추가/상태 버튼
                                                if is_monitored {
                                                    ui.label(
                                                        RichText::new("[모니터링 중]")
                                                            .size(10.0)
                                                            .color(Color32::GREEN),
                                                    );
                                                } else if ui.small_button("+ 모니터링").clicked() {
                                                    item_to_add_monitored = Some(row.display_name.clone());
                                                }

                                                // 찜 추가/해제 버튼
                                                if is_fav {
                                                    if ui.small_button(RichText::new("★ 찜됨").color(Color32::from_rgb(255, 215, 0))).clicked() {
                                                        item_to_toggle_fav_from_search = Some(row.display_name.clone());
                                                    }
                                                } else if ui.small_button(RichText::new("⭐ 찜 추가").color(Color32::from_rgb(120, 220, 255))).clicked() {
                                                    item_to_toggle_fav_from_search = Some(row.display_name.clone());
                                                }
                                            },
                                        );
                                    });
                                }

                                if let Some(name) = item_to_toggle_fav_from_search {
                                    if self.toggle_favorite(&name) {
                                        if !self.has_monitored_item(&name) {
                                            self.add_item_to_monitored(&name);
                                        }
                                        self.selected_item = name;
                                    }
                                }
                                if let Some(name) = item_to_add_monitored {
                                    self.add_item_to_monitored(&name);
                                }
                            });
                    });
                    if do_add_all_monitored {
                        self.add_items_to_monitored_batch(&unmonitored_names);
                    }
                }

                if let Some(err) = &self.search_error_msg {
                    ui.label(RichText::new(err).size(11.0).color(Color32::LIGHT_RED));
                }

                ui.add_space(4.0);
                ui.separator();

                // 3. 필터링된 모니터링 아이템 목록 (440px HTS 4열 레이아웃)
                let items_to_show = self.get_group_items(self.selected_group);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} 목록 ({}개)",
                            self.selected_group.label(),
                            items_to_show.len()
                        ))
                        .size(12.0)
                        .color(Color32::LIGHT_BLUE),
                    );

                    let period_label = if self.period_days == 0 {
                        "전체 기간".to_string()
                    } else {
                        format!("최근 {}일", self.period_days)
                    };
                    ui.label(
                        RichText::new(format!("({})", period_label))
                            .size(11.0)
                            .color(Color32::GRAY),
                    );
                });

                ui.add_space(2.0);

                // HTS 4열 반응형 컬럼 좌표 계산 (스크롤바 폭을 고려해 헤더와 데이터 행 1:1 수직 칼정렬)
                let h_available_w = ui.available_width();
                let table_ref_w = (h_available_w - 14.0).max(460.0);
                let (h_rect, _) = ui.allocate_exact_size(
                    egui::vec2(h_available_w, 20.0),
                    egui::Sense::hover(),
                );
                let h_base_x = h_rect.min.x;
                let h_center_y = h_rect.center().y;
                let (h_col_cur, h_col_min, h_col_max, _) = compute_market_columns(h_base_x, table_ref_w);

                // 컬럼 1: 찜 & 품목명
                ui.painter().text(
                    egui::pos2(h_base_x + 6.0, h_center_y),
                    egui::Align2::LEFT_CENTER,
                    "찜",
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(255, 215, 80),
                );
                ui.painter().text(
                    egui::pos2(h_base_x + 28.0, h_center_y),
                    egui::Align2::LEFT_CENTER,
                    "품목명",
                    egui::FontId::proportional(11.0),
                    Color32::GRAY,
                );
                // 컬럼 2: 현재가
                ui.painter().text(
                    egui::pos2(h_col_cur, h_center_y),
                    egui::Align2::RIGHT_CENTER,
                    "현재가",
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(250, 190, 80),
                );
                // 컬럼 3: 기간 최저
                ui.painter().text(
                    egui::pos2(h_col_min, h_center_y),
                    egui::Align2::RIGHT_CENTER,
                    "기간 최저",
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(100, 210, 255),
                );
                // 컬럼 4: 기간 최고
                ui.painter().text(
                    egui::pos2(h_col_max, h_center_y),
                    egui::Align2::RIGHT_CENTER,
                    "기간 최고",
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(255, 120, 120),
                );
                ui.separator();

                let mut item_to_remove: Option<String> = None;
                let mut item_to_toggle_fav: Option<String> = None;

                let upper_overhead = if self.market_search_results.is_empty() { 155.0 } else { 355.0 };
                let list_height = (total_height - upper_overhead).max(380.0);

                egui::ScrollArea::vertical()
                    .id_salt("market_items_list_scroll")
                    .drag_to_scroll(false)
                    .auto_shrink([false, false])
                    .min_scrolled_height(list_height)
                    .max_height(list_height)
                    .show(ui, |ui| {
                        for name in items_to_show {
                            let is_selected = self.selected_item == name;

                            // 1. 현재 최저가 (거래소 등록 최저가 - D 제외 숫자만, ZZ 호환)
                            let cur_price_str = if let Some(p) = self.get_cached_price(&name) {
                                format_number(p)
                            } else {
                                "-".to_string()
                            };

                            // 2. 조회 기간 내 최저가 / 최고가 산출 (D 제외 숫자만)
                            let (p_min, p_max) = self.get_period_min_max(&name);
                            let min_price_str = if let Some(p) = p_min {
                                format_number(p)
                            } else {
                                "-".to_string()
                            };
                            let max_price_str = if let Some(p) = p_max {
                                format_number(p)
                            } else {
                                "-".to_string()
                            };

                            let is_deletable = self.selected_group == ItemGroup::All
                                && !crate::config::DEFAULT_MONITORED_NAMES.contains(&name.as_str())
                                && !crate::config::GROUP_MATERIALS.contains(&name.as_str());

                            ui.push_id(&name, |ui| {
                                let row_height = 26.0;
                                let available_w = ui.available_width();
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(available_w, row_height),
                                    egui::Sense::click(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                                let base_x = rect.min.x;
                                let center_y = rect.center().y;
                                let (col_cur, col_min, col_max, del_left) = compute_market_columns(base_x, table_ref_w);

                                let mut del_clicked = false;
                                let mut fav_clicked = false;

                                // 0. 찜 토글 버튼 (base_x + 2.0 ~ base_x + 24.0)
                                let is_fav = self.is_favorite(&name);
                                let fav_rect = egui::Rect::from_min_max(
                                    egui::pos2(base_x + 2.0, rect.min.y + 2.0),
                                    egui::pos2(base_x + 24.0, rect.max.y - 2.0),
                                );
                                let fav_resp = ui
                                    .interact(fav_rect, ui.id().with("fav_btn"), egui::Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(if is_fav { "찜 해제" } else { "관심 장비로 찜하기" });
                                if fav_resp.clicked() {
                                    fav_clicked = true;
                                    item_to_toggle_fav = Some(name.clone());
                                }

                                if is_deletable {
                                    let del_rect = egui::Rect::from_min_max(
                                        egui::pos2(del_left, rect.min.y + 3.0),
                                        egui::pos2((del_left + 26.0).min(rect.max.x - 2.0), rect.max.y - 3.0),
                                    );
                                    let del_resp = ui
                                        .interact(del_rect, ui.id().with("del_btn"), egui::Sense::click())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let del_bg = if del_resp.hovered() {
                                        Color32::from_rgb(180, 50, 50)
                                    } else {
                                        Color32::from_rgb(70, 75, 85)
                                    };
                                    ui.painter().rect_filled(del_rect, 3.0, del_bg);
                                    ui.painter().text(
                                        del_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "삭제",
                                        egui::FontId::proportional(10.0),
                                        Color32::WHITE,
                                    );
                                    if del_resp.clicked() {
                                        del_clicked = true;
                                        item_to_remove = Some(name.clone());
                                    }
                                }

                                if !del_clicked && !fav_clicked && resp.clicked() {
                                    self.selected_item = name.clone();
                                }

                                // 행 배경 하이라이트 (선택 시 진한 파랑, 마우스 오버 시 소프트 하이라이트)
                                let bg_color = if is_selected {
                                    Color32::from_rgb(25, 70, 110)
                                } else if resp.hovered() {
                                    Color32::from_rgb(45, 50, 60)
                                } else {
                                    Color32::TRANSPARENT
                                };
                                ui.painter().rect_filled(rect, 4.0, bg_color);

                                // 찜 아이콘 페인팅 (골드 별 or 어두운 별)
                                let (fav_icon, fav_color) = if is_fav {
                                    ("★", Color32::from_rgb(255, 215, 0))
                                } else {
                                    ("☆", Color32::from_rgb(110, 120, 135))
                                };
                                ui.painter().text(
                                    fav_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    fav_icon,
                                    egui::FontId::proportional(13.0),
                                    fav_color,
                                );

                                // 컬럼 1: 좌측 품목명 텍스트 페인팅 (가격 컬럼 침범 방지를 위한 클리핑)
                                let text_color = if is_selected {
                                    Color32::WHITE
                                } else {
                                    Color32::from_rgb(210, 220, 230)
                                };
                                let name_clip = egui::Rect::from_min_max(
                                    egui::pos2(base_x + 26.0, rect.min.y),
                                    egui::pos2((col_cur - 76.0).max(base_x + 80.0), rect.max.y),
                                );
                                ui.painter().with_clip_rect(name_clip).text(
                                    egui::pos2(base_x + 28.0, center_y),
                                    egui::Align2::LEFT_CENTER,
                                    &name,
                                    egui::FontId::proportional(12.0),
                                    text_color,
                                );

                                // 컬럼 2: 현재가 (골드)
                                let cur_price_color = Color32::from_rgb(250, 190, 80);
                                ui.painter().text(
                                    egui::pos2(col_cur, center_y),
                                    egui::Align2::RIGHT_CENTER,
                                    cur_price_str,
                                    egui::FontId::proportional(11.5),
                                    cur_price_color,
                                );

                                // 컬럼 3: 기간 최저가 (청량한 민트/하늘)
                                let min_price_color = Color32::from_rgb(100, 210, 255);
                                ui.painter().text(
                                    egui::pos2(col_min, center_y),
                                    egui::Align2::RIGHT_CENTER,
                                    min_price_str,
                                    egui::FontId::proportional(11.5),
                                    min_price_color,
                                );

                                // 컬럼 4: 기간 최고가 (산뜻한 로즈/오렌지)
                                let max_price_color = Color32::from_rgb(255, 120, 120);
                                ui.painter().text(
                                    egui::pos2(col_max, center_y),
                                    egui::Align2::RIGHT_CENTER,
                                    max_price_str,
                                    egui::FontId::proportional(11.5),
                                    max_price_color,
                                );

                                ui.add_space(2.0);
                            });
                        }
                    });

                if let Some(del_name) = item_to_remove {
                    self.remove_item_from_monitored(&del_name);
                }
                if let Some(fav_item) = item_to_toggle_fav {
                    self.toggle_favorite(&fav_item);
                }
            });

            ui.separator();

            // 우측 메인 패널: 다중 라인 비교 그래프 (egui_plot) + 상세 요약
            ui.vertical(|ui| {
                let current_group = self.selected_group;
                let is_group_mode = current_group != ItemGroup::All;
                let group_items = self.get_group_items(current_group);

                // 1. 그룹 모드일 때 조회 기간 내 변동량(최고가 - 최저가) 기준 내림차순 정렬 및 상위 5개 선별
                let mut ranked_items: Vec<(String, i64, i64)> = Vec::new(); // (품목명, 변동량, 최신가)
                if is_group_mode {
                    for item_name in &group_items {
                        let snaps = self.get_filtered_snapshots(item_name);
                        if !snaps.is_empty() {
                            let min_p = snaps.iter().map(|s| s.min_unit_price).min().unwrap_or(0);
                            let max_p = snaps.iter().map(|s| s.min_unit_price).max().unwrap_or(0);
                            let vol = max_p - min_p;
                            let latest = snaps.last().map(|s| s.min_unit_price).unwrap_or(0);
                            ranked_items.push((item_name.clone(), vol, latest));
                        }
                    }
                    // 변동량 내림차순 정렬 (동률 시 최신 가격 내림차순)
                    ranked_items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
                }

                let is_truncated = is_group_mode && group_items.len() > 5;
                let display_items: Vec<String> = if is_group_mode {
                    if ranked_items.is_empty() {
                        group_items.iter().take(5).cloned().collect()
                    } else {
                        ranked_items.iter().take(5).map(|(name, _, _)| name.clone()).collect()
                    }
                } else {
                    vec![self.selected_item.clone()]
                };

                // 최대 변동폭 품목 식별 (강조 하이라이트용)
                let most_volatile_item = ranked_items.first().and_then(|(name, vol, _)| if *vol > 0 { Some(name.clone()) } else { None });

                let period_hint = if self.period_days == 0 {
                    "(전체 기간)".to_string()
                } else {
                    format!("(최근 {}일간)", self.period_days)
                };

                // 2. 상단 헤더 텍스트 렌더링
                ui.horizontal(|ui| {
                    if is_group_mode {
                        let sub_hint = if is_truncated {
                            format!("(변동량 상위 5개 품목 / 총 {}개 중) {}", group_items.len(), period_hint)
                        } else {
                            format!("(동일 카테고리 품목 간 다중 라인 상호 비교) {}", period_hint)
                        };
                        ui.heading(
                            RichText::new(format!("{} 비교 분석", current_group.label()))
                                .size(18.0)
                                .color(Color32::WHITE),
                        );
                        ui.label(RichText::new(sub_hint).color(Color32::GRAY));
                    } else {
                        ui.heading(
                            RichText::new(&self.selected_item)
                                .size(18.0)
                                .color(Color32::WHITE),
                        );
                        if let Some(price) = self.get_cached_price(&self.selected_item) {
                            ui.label(
                                RichText::new(format!("현재 최저가: {} 데카", format_number(price)))
                                    .size(16.0)
                                    .strong()
                                    .color(Color32::from_rgb(250, 190, 80)),
                            );
                        }
                        ui.label(RichText::new(period_hint).color(Color32::GRAY));
                    }
                });

                ui.add_space(6.0);

                // 3. 변동량 가시성 극대화를 위한 Y축 최적 하한/상한 여백 계산 (선택 기간 필터 적용)
                let mut plot_min_price = i64::MAX;
                let mut plot_max_price = 0_i64;
                let mut has_plot_data = false;

                for name in &display_items {
                    let snaps = self.get_filtered_snapshots(name);
                    for s in snaps {
                        has_plot_data = true;
                        if s.min_unit_price < plot_min_price {
                            plot_min_price = s.min_unit_price;
                        }
                        if s.min_unit_price > plot_max_price {
                            plot_max_price = s.min_unit_price;
                        }
                    }
                }

                let (y_include_min, y_include_max) = if has_plot_data && plot_min_price <= plot_max_price {
                    let spread = (plot_max_price - plot_min_price) as f64;
                    let margin = (spread * 0.20).max((plot_max_price as f64) * 0.05).max(10.0);
                    let y_min = ((plot_min_price as f64) - margin).max(0.0);
                    let y_max = (plot_max_price as f64) + margin;
                    (y_min, y_max)
                } else {
                    (0.0, 1000.0)
                };

                // 4. 그래프 (Plot) 영역: 720p 최적 높이(240px) + 자동 뷰 리셋 + 변동량 극대화 스케일
                let plot_height = 240.0;
                let plot_id = if is_group_mode {
                    format!("market_plot_group_{:?}_{}", current_group, self.period_days)
                } else {
                    format!("market_plot_item_{}_{}", self.selected_item, self.period_days)
                };

                Plot::new(plot_id)
                    .legend(Legend::default().position(egui_plot::Corner::LeftTop))
                    .height(plot_height)
                    .show_axes([true, true])
                    .show_grid(true)
                    .include_y(y_include_min) // 변동량 가시성을 살리는 최적 하한선 (음수 방지)
                    .include_y(y_include_max) // 변동량 가시성을 살리는 최적 상한선
                    .clamp_grid(true) // 그리드가 마이너스로 스크롤/줌 되지 않도록 제약
                    .x_axis_formatter(|mark, _range| {
                        if !mark.value.is_finite() {
                            return String::new();
                        }
                        chrono::DateTime::from_timestamp(mark.value as i64, 0)
                            .map(|dt| dt.format("%m/%d %H:%M").to_string())
                            .unwrap_or_default()
                    })
                    .y_axis_formatter(|mark, _range| {
                        if !mark.value.is_finite() {
                            return String::new();
                        }
                        if mark.value < 0.0 {
                            "0".to_string()
                        } else {
                            format_number(mark.value as i64)
                        }
                    })
                    .show(ui, |plot_ui| {
                        let colors = [
                            Color32::from_rgb(255, 180, 50),  // Gold
                            Color32::from_rgb(80, 200, 255),  // Sky Blue
                            Color32::from_rgb(120, 240, 140), // Light Green
                            Color32::from_rgb(255, 120, 150), // Coral Pink
                            Color32::from_rgb(210, 140, 255), // Purple
                        ];

                        if is_group_mode {
                            // 상위 5개 품목만 렌더링 (범례 넘침 완전 방지)
                            for (idx, item_name) in display_items.iter().enumerate() {
                                let snaps = self.get_filtered_snapshots(item_name);
                                if !snaps.is_empty() {
                                    let points = self.build_plot_points(item_name);

                                    let is_highest_vol = most_volatile_item.as_ref() == Some(item_name);
                                    let line_width = if is_highest_vol { 3.5_f32 } else { 1.8_f32 };
                                    let color = if is_highest_vol {
                                        Color32::from_rgb(255, 230, 80) // 강조: 밝은 네온 골드
                                    } else {
                                        colors[idx % colors.len()]
                                    };

                                    // 참조표(Legend)에 품목명 + 현재 최저가 동시 표기
                                    let price_str = if let Some(p) = self.get_cached_price(item_name) {
                                        format!("{} 데카", format_number(p))
                                    } else {
                                        "시세없음".to_string()
                                    };

                                    let label_name = if is_highest_vol {
                                        format!("{} ({}) [변동 최대!]", item_name, price_str)
                                    } else {
                                        format!("{} ({})", item_name, price_str)
                                    };

                                    plot_ui.line(
                                        Line::new(points)
                                            .name(label_name)
                                            .color(color)
                                            .width(line_width),
                                    );
                                }
                            }
                        } else {
                            let snaps = self.get_filtered_snapshots(&self.selected_item);
                            if !snaps.is_empty() {
                                let points = self.build_plot_points(&self.selected_item);

                                let price_str = if let Some(p) = self.get_cached_price(&self.selected_item) {
                                    format!("{} 데카", format_number(p))
                                } else {
                                    "시세없음".to_string()
                                };
                                let label_name = format!("{} ({})", self.selected_item, price_str);

                                plot_ui.line(
                                    Line::new(points)
                                        .name(label_name)
                                        .color(Color32::from_rgb(255, 190, 60))
                                        .width(3.0_f32),
                                );
                            }
                        }
                    });

                ui.add_space(6.0);
                ui.separator();

                // v1.3.0: 상세 호가 3단계 & 최근 평균 거래가 (온디맨드 조회, 1초당 1회 제한)
                if strip_zz_suffix(&self.price_detail_item) != strip_zz_suffix(&self.selected_item) {
                    self.price_detail_seq = self.price_detail_seq.wrapping_add(1);
                    self.price_detail_item = self.selected_item.clone();
                    self.price_detail_result = None;
                    self.price_detail_error = None;
                    self.is_loading_price_detail = false;
                }

                ui.horizontal(|ui| {
                    let btn_label = if self.is_loading_price_detail {
                        "호가 조회 중..."
                    } else {
                        "🔍 호가 상세 / 평균가 조회"
                    };
                    if ui
                        .add_enabled(
                            !self.is_loading_price_detail,
                            egui::Button::new(RichText::new(btn_label).size(12.0).strong()),
                        )
                        .on_hover_text("인게임 거래소의 최근 평균 거래가와 최저 3단계 호가·수량을 조회합니다 (1초당 1회)")
                        .clicked()
                    {
                        let target = self.selected_item.clone();
                        self.fetch_price_detail(&target);
                    }
                    if let Some(err) = &self.price_detail_error {
                        ui.label(RichText::new(err).size(11.0).color(Color32::LIGHT_RED));
                    }
                });

                if let Some(detail) = &self.price_detail_result {
                    egui::Frame::none()
                        .fill(Color32::from_rgb(24, 30, 40))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(58, 74, 98)))
                        .rounding(6.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if let Some(avg) = detail.average_unit_price {
                                    ui.label(
                                        RichText::new(format!("평균 거래가: {} 데카", format_number(avg)))
                                            .size(12.0)
                                            .strong()
                                            .color(Color32::from_rgb(130, 210, 255)),
                                    );
                                    if let Some(min_ask) = detail.min_ask_unit_price {
                                        if avg > 0 {
                                            let diff_pct = ((min_ask - avg) as f64 / avg as f64) * 100.0;
                                            let (tag, color) = if diff_pct <= -5.0 {
                                                (format!("{:+.1}% 저평가", diff_pct), Color32::from_rgb(100, 235, 120))
                                            } else if diff_pct >= 5.0 {
                                                (format!("{:+.1}% 고평가", diff_pct), Color32::from_rgb(255, 130, 130))
                                            } else {
                                                (format!("{:+.1}% 적정", diff_pct), Color32::from_rgb(250, 200, 90))
                                            };
                                            ui.label(RichText::new(tag).size(11.5).strong().color(color));
                                        }
                                    }
                                }
                                if let (Some(min_a), Some(max_a)) = (detail.min_ask_unit_price, detail.max_ask_unit_price) {
                                    ui.label(
                                        RichText::new(format!(
                                            "| 매물 범위: {} ~ {} 데카",
                                            format_number(min_a),
                                            format_number(max_a)
                                        ))
                                        .size(11.5)
                                        .color(Color32::LIGHT_GRAY),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("| 현재 매물 품절")
                                            .size(11.5)
                                            .color(Color32::from_rgb(255, 160, 100)),
                                    );
                                }
                            });

                            if !detail.price_tiers.is_empty() {
                                ui.add_space(4.0);
                                egui::Grid::new("price_detail_tiers_grid")
                                    .striped(true)
                                    .spacing([18.0, 2.0])
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("호가 단계").size(11.0).color(Color32::GRAY));
                                        ui.label(RichText::new("단가 (데카)").size(11.0).color(Color32::GRAY));
                                        ui.label(RichText::new("수량").size(11.0).color(Color32::GRAY));
                                        ui.label(RichText::new("구간 소계").size(11.0).color(Color32::GRAY));
                                        ui.end_row();

                                        for (i, tier) in detail.price_tiers.iter().enumerate() {
                                            ui.label(RichText::new(format!("{}순위", i + 1)).size(11.0));
                                            ui.label(
                                                RichText::new(format_number(tier.unit_price))
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(255, 200, 80)),
                                            );
                                            ui.label(RichText::new(format!("{}개", format_number(tier.count))).size(11.0));
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} 데카",
                                                    format_number(tier.unit_price.saturating_mul(tier.count))
                                                ))
                                                .size(11.0)
                                                .color(Color32::LIGHT_GRAY),
                                            );
                                            ui.end_row();
                                        }
                                    });
                            }
                        });
                }

                ui.add_space(6.0);
                ui.separator();

                // 하단: 최근 스냅샷 히스토리 테이블 (ZZ 호환 get_filtered_snapshots 적용)
                ui.label(
                    RichText::new(format!("최근 최저가 수집 기록 - {}", self.selected_item))
                        .size(13.0)
                        .strong(),
                );

                let snaps_list = self.get_filtered_snapshots(&self.selected_item);
                if !snaps_list.is_empty() {
                    let history_height = (total_height - plot_height - 90.0).max(220.0);
                    egui::ScrollArea::vertical()
                        .id_salt("market_history_table_scroll")
                        .drag_to_scroll(false)
                        .auto_shrink([false, false])
                        .min_scrolled_height(history_height)
                        .max_height(history_height)
                        .show(ui, |ui| {
                            egui::Grid::new("snapshot_history_grid")
                                .striped(true)
                                .min_col_width(120.0)
                                .show(ui, |ui| {
                                    ui.label(RichText::new("수집 일시").strong().color(Color32::GRAY));
                                    ui.label(RichText::new("최저가 (데카)").strong().color(Color32::GRAY));
                                    ui.label(RichText::new("재고 상태").strong().color(Color32::GRAY));
                                    ui.end_row();

                                    for s in snaps_list.iter().rev().take(15) {
                                        let stock_str = if s.in_stock { "재고있음" } else { "품절" };
                                        let stock_color = if s.in_stock {
                                            Color32::from_rgb(120, 220, 140)
                                        } else {
                                            Color32::LIGHT_RED
                                        };

                                        ui.label(&s.scraped_at);
                                        ui.label(
                                            RichText::new(format_number(s.min_unit_price))
                                                .color(Color32::from_rgb(255, 200, 80))
                                                .strong(),
                                        );
                                        ui.label(RichText::new(stock_str).color(stock_color));
                                        ui.end_row();
                                    }
                                });
                        });
                }
            });
        });
    }

    /// 탭 2: 제작 아이템 계산기 뷰 (단일 상세 vs 전품목 기회비용 일괄 비교)
    fn view_craft_calculator(&mut self, ui: &mut egui::Ui) {
        // 상단 뷰 모드 전환 & 재고 기준 안내 바
        ui.horizontal(|ui| {
            let is_single = self.craft_view_mode == CraftViewMode::SingleDetail;
            if ui
                .selectable_label(
                    is_single,
                    RichText::new(" 🔍 단일 레시피 상세 ").size(13.0).strong(),
                )
                .clicked()
            {
                self.craft_view_mode = CraftViewMode::SingleDetail;
            }

            let is_all = self.craft_view_mode == CraftViewMode::AllItemsCompare;
            if ui
                .selectable_label(
                    is_all,
                    RichText::new(" 📊 전품목 매각·제작 기회비용 일괄 비교 ")
                        .size(13.0)
                        .strong()
                        .color(if is_all {
                            Color32::from_rgb(255, 215, 80)
                        } else {
                            Color32::from_rgb(130, 210, 255)
                        }),
                )
                .clicked()
            {
                self.craft_view_mode = CraftViewMode::AllItemsCompare;
                self.recalculate_all_recipes();
            }

            ui.separator();

            if self.cli_connected {
                ui.label(
                    RichText::new("● 실시간 인벤토리 연동 중 (거래소 수수료 10% 기준)")
                        .size(11.5)
                        .color(Color32::from_rgb(110, 230, 140)),
                );
            } else {
                ui.label(
                    RichText::new("※ 게임 미연동 — 과거 동기화 재고 기준 (수수료 10% 공제)")
                        .size(11.5)
                        .color(Color32::from_rgb(250, 190, 80)),
                );
            }
        });
        ui.separator();

        if self.craft_view_mode == CraftViewMode::AllItemsCompare {
            self.view_craft_all_items_compare(ui);
            return;
        }

        let total_height = ui.available_height();

        ui.horizontal(|ui| {
            // 좌측 패널 (너비 340px)
            ui.vertical(|ui| {
                ui.set_width(340.0);

                // 1. 현재 직업 필터 체크박스 (자동 감지된 직업명 표시)
                let prev_job_filter = self.job_only_filter;
                ui.checkbox(
                    &mut self.job_only_filter,
                    RichText::new(format!("내 직업({}) 전용 장비만 보기", self.job_name))
                        .color(Color32::from_rgb(130, 220, 150))
                        .strong(),
                );
                if prev_job_filter != self.job_only_filter {
                    self.select_first_filtered_recipe();
                }

                ui.add_space(4.0);

                // 2. 분류 필터 ([전체], [해연], [잔영])
                ui.horizontal(|ui| {
                    ui.label(RichText::new("분류:").size(11.0).color(Color32::GRAY));
                    for cat in &["전체", "해연", "잔영"] {
                        if ui
                            .selectable_label(self.craft_grade_filter == *cat, *cat)
                            .clicked()
                        {
                            self.craft_grade_filter = cat.to_string();
                            self.select_first_filtered_recipe();
                        }
                    }
                });

                ui.add_space(2.0);

                // 3. 부위 3분할 필터 ([전체], [무기], [방어구], [장신구])
                ui.horizontal(|ui| {
                    ui.label(RichText::new("부위:").size(11.0).color(Color32::GRAY));
                    if ui
                        .selectable_label(self.craft_slot_filter.is_none(), "전체")
                        .clicked()
                    {
                        self.craft_slot_filter = None;
                        self.select_first_filtered_recipe();
                    }
                    if ui
                        .selectable_label(
                            self.craft_slot_filter == Some(EquipmentSlot::Weapon),
                            "무기",
                        )
                        .clicked()
                    {
                        self.craft_slot_filter = Some(EquipmentSlot::Weapon);
                        self.select_first_filtered_recipe();
                    }
                    if ui
                        .selectable_label(
                            self.craft_slot_filter == Some(EquipmentSlot::Armor),
                            "방어구",
                        )
                        .clicked()
                    {
                        self.craft_slot_filter = Some(EquipmentSlot::Armor);
                        self.select_first_filtered_recipe();
                    }
                    if ui
                        .selectable_label(
                            self.craft_slot_filter == Some(EquipmentSlot::Accessory),
                            "장신구",
                        )
                        .clicked()
                    {
                        self.craft_slot_filter = Some(EquipmentSlot::Accessory);
                        self.select_first_filtered_recipe();
                    }
                });

                ui.add_space(4.0);

                // 4. 검색창
                ui.horizontal(|ui| {
                    ui.label("검색:");
                    ui.text_edit_singleline(&mut self.craft_search_query);
                });

                ui.add_space(4.0);

                // 5. 필터링된 레시피 목록 계산 (직업별 1:1 무기 + 방어구 + 장신구 매핑 적용)
                let query = self.craft_search_query.trim().to_lowercase();
                let job_filter = self.job_only_filter;
                let current_job = self.job_name.clone();
                let grade_filter = self.craft_grade_filter.clone();
                let slot_filter = self.craft_slot_filter;

                let filtered_recipes: Vec<RecipeRecord> = self
                    .all_recipes
                    .iter()
                    .filter(|r| {
                        if job_filter && !is_job_equipment(&current_job, &r.display_name) {
                            return false;
                        }
                        if grade_filter != "전체" && !r.display_name.contains(&grade_filter) {
                            return false;
                        }
                        if let Some(target_slot) = slot_filter {
                            if get_equipment_slot(&r.display_name) != target_slot {
                                return false;
                            }
                        }
                        if !query.is_empty() && !r.display_name.to_lowercase().contains(&query) {
                            return false;
                        }
                        true
                    })
                    .cloned()
                    .collect();

                ui.label(
                    RichText::new(format!("제작 가능 장비 ({}종)", filtered_recipes.len()))
                        .size(12.0)
                        .color(Color32::LIGHT_BLUE),
                );

                let left_recipe_height = (total_height - 180.0).max(420.0);
                egui::ScrollArea::vertical()
                    .id_salt("craft_recipes_list_scroll")
                    .drag_to_scroll(false)
                    .auto_shrink([false, false])
                    .min_scrolled_height(left_recipe_height)
                    .max_height(left_recipe_height)
                    .show(ui, |ui| {
                        for rec in filtered_recipes {
                            let is_sel = match &self.selected_recipe {
                                Some(cur) => cur.display_name == rec.display_name,
                                None => false,
                            };

                            let resp = ui.selectable_label(
                                is_sel,
                                RichText::new(&rec.display_name).strong(),
                            );
                            if resp.clicked() {
                                self.selected_recipe = Some(rec);
                                self.recalculate_cost();
                            }
                        }
                    });
            });

            ui.separator();

            // 우측 메인 패널
            ui.vertical(|ui| {
                if let Some(recipe) = self.selected_recipe.clone() {
                    let norm_succ = if recipe.success_rate > 0.0 && recipe.success_rate <= 1.0 {
                        recipe.success_rate * 100.0
                    } else {
                        recipe.success_rate
                    };
                    let norm_crit = if recipe.critical_success_rate > 0.0 && recipe.critical_success_rate <= 1.0 {
                        recipe.critical_success_rate * 100.0
                    } else {
                        recipe.critical_success_rate
                    };

                    ui.horizontal(|ui| {
                        ui.heading(
                            RichText::new(&recipe.display_name)
                                .size(20.0)
                                .color(Color32::WHITE),
                        );

                        ui.label(
                            RichText::new(format!(
                                "(성공률: {}% / 대성공: {}%)",
                                format_rate(norm_succ),
                                format_rate(norm_crit)
                            ))
                            .color(Color32::GRAY),
                        );

                        if let Some((craftable, reason)) =
                            self.craft_status_cache.get(strip_zz_suffix(&recipe.display_name))
                        {
                            if *craftable {
                                ui.label(
                                    RichText::new("[제작 가능]")
                                        .size(12.0)
                                        .strong()
                                        .color(Color32::from_rgb(100, 235, 120)),
                                );
                            } else {
                                let label = reason
                                    .as_deref()
                                    .map(craft_reason_label)
                                    .unwrap_or("조건 미충족");
                                ui.label(
                                    RichText::new(format!("[제작 불가: {}]", label))
                                        .size(12.0)
                                        .strong()
                                        .color(Color32::from_rgb(255, 145, 110)),
                                );
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .checkbox(
                                    &mut self.craft_consider_critical,
                                    RichText::new("대성공 감안 (+1개)").size(12.0),
                                )
                                .on_hover_text("대성공 시 완제품 2개 산출 기대값을 반영하여 소요 시도 횟수를 절감합니다.")
                                .changed()
                            {
                                self.recalculate_cost();
                                self.recalculate_all_recipes();
                            }

                            ui.add_space(8.0);

                            if ui
                                .checkbox(
                                    &mut self.craft_consider_success,
                                    RichText::new("성공률 감안").size(12.0).strong(),
                                )
                                .on_hover_text("성공률 미달 시 추가 시도 비용(1/성공률)을 제작비 기대값에 반영합니다.")
                                .changed()
                            {
                                self.recalculate_cost();
                                self.recalculate_all_recipes();
                            }

                            ui.add_space(12.0);

                            if ui.button(" + ").clicked() {
                                self.craft_quantity = (self.craft_quantity + 1).min(99);
                                self.recalculate_cost();
                                self.recalculate_all_recipes();
                            }
                            ui.label(
                                RichText::new(format!("{} 회", self.craft_quantity))
                                    .size(15.0)
                                    .strong(),
                            );
                            if ui.button(" - ").clicked() {
                                self.craft_quantity = (self.craft_quantity - 1).max(1);
                                self.recalculate_cost();
                                self.recalculate_all_recipes();
                            }
                            ui.label("제작 횟수:");
                        });
                    });

                    ui.add_space(8.0);

                    // 4단 가격 및 매각 기회비용 비교 카드 그리드
                    if let Some(calc) = &self.cost_calculation {
                        let finished_str = if let Some(fp) = calc.product_total_market_price {
                            format!("{} 데카", format_number(fp))
                        } else {
                            "매물 없음".to_string()
                        };

                        let full_craft_str = format!("{} 데카", format_number(calc.total_material_cost));
                        let actual_craft_str = format!("{} 데카", format_number(calc.user_inventory_gap_cost));

                        let (sell_buy_str, sell_buy_color, d_sub_text) = if let Some(net_buy) = calc.buy_after_selling_net_cost {
                            if net_buy <= 0 {
                                (
                                    format!("+{} 데카 남음!", format_number(-net_buy)),
                                    Color32::from_rgb(100, 235, 255),
                                    format!("투입분 매각(90%): {} 데카", format_number(calc.owned_materials_sell_net)),
                                )
                            } else {
                                (
                                    format!("{} 데카", format_number(net_buy)),
                                    Color32::from_rgb(130, 200, 255),
                                    format!("투입분 매각(90%): {} 데카 차감", format_number(calc.owned_materials_sell_net)),
                                )
                            }
                        } else {
                            (
                                "-".to_string(),
                                Color32::GRAY,
                                format!("투입분 매각(90%): {} 데카", format_number(calc.owned_materials_sell_net)),
                            )
                        };

                        let b_sub_text = if calc.consider_success && calc.consider_critical {
                            format!("성공 {}% + 대성공 {}% ({:.2}회)", norm_succ as i32, norm_crit as i32, calc.expected_attempts)
                        } else if calc.consider_success {
                            format!("성공률 {}% 감안 ({:.2}회)", norm_succ as i32, calc.expected_attempts)
                        } else if calc.consider_critical {
                            format!("대성공 {}% 감안 ({:.2}회)", norm_crit as i32, calc.expected_attempts)
                        } else {
                            "100% 성공 기준 (1회 원가)".to_string()
                        };

                        let c_sub_text = if calc.consider_success || calc.consider_critical {
                            "직접 제작 시 추가 현금 지출"
                        } else {
                            "보유분 차감 후 추가 현금 지출"
                        };

                        ui.columns(4, |cols| {
                            cols[0].group(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("A. 완제품 마켓 최저가").size(11.5).color(Color32::GRAY));
                                ui.label(
                                    RichText::new(finished_str)
                                        .size(16.5)
                                        .strong()
                                        .color(Color32::LIGHT_BLUE),
                                );
                                ui.label(RichText::new("완제품 즉시 구매가").size(10.5).color(Color32::DARK_GRAY));
                            });

                            cols[1].group(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("B. 전량 구매 제작비").size(11.5).color(Color32::GRAY));
                                ui.label(
                                    RichText::new(full_craft_str)
                                        .size(16.5)
                                        .strong()
                                        .color(Color32::from_rgb(250, 190, 60)),
                                );
                                ui.label(RichText::new(b_sub_text).size(10.5).color(Color32::DARK_GRAY));
                            });

                            cols[2].group(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("C. 부족분 실구매액 (제작)").size(11.5).color(Color32::GRAY));
                                ui.label(
                                    RichText::new(actual_craft_str)
                                        .size(16.5)
                                        .strong()
                                        .color(Color32::from_rgb(110, 230, 140)),
                                );
                                ui.label(RichText::new(c_sub_text).size(10.5).color(Color32::DARK_GRAY));
                            });

                            cols[3].group(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("D. 재료매각(90%) 후 구매").size(11.5).color(Color32::GRAY));
                                ui.label(
                                    RichText::new(sell_buy_str)
                                        .size(16.5)
                                        .strong()
                                        .color(sell_buy_color),
                                );
                                ui.label(RichText::new(d_sub_text).size(10.5).color(Color32::DARK_GRAY));
                            });
                        });

                        ui.add_space(8.0);

                        // 기회비용 반영 추천 판정 배너 (제작 유리=초록 / 매각후구매 유리=스카이블루 / 시세미수집·불가=빨강)
                        let verdict_text = &calc.recommendation;
                        let (tag, tag_color, banner_bg, banner_stroke) = if calc.has_missing_prices || calc.craft_advantage_over_sell_buy.is_none() {
                            (
                                "[주의]",
                                Color32::YELLOW,
                                Color32::from_rgb(55, 30, 30),
                                Color32::from_rgb(130, 70, 70),
                            )
                        } else {
                            let adv = calc.craft_advantage_over_sell_buy.unwrap_or(0);
                            if adv > 0 {
                                (
                                    "[제작 추천]",
                                    Color32::from_rgb(110, 240, 130),
                                    Color32::from_rgb(22, 55, 34),
                                    Color32::from_rgb(70, 130, 90),
                                )
                            } else if adv < 0 {
                                (
                                    "[매각·구매 추천]",
                                    Color32::from_rgb(110, 220, 255),
                                    Color32::from_rgb(20, 44, 68),
                                    Color32::from_rgb(70, 120, 170),
                                )
                            } else {
                                (
                                    "[동일]",
                                    Color32::LIGHT_GRAY,
                                    Color32::from_rgb(40, 44, 52),
                                    Color32::from_rgb(80, 90, 105),
                                )
                            }
                        };

                        egui::Frame::none()
                            .fill(banner_bg)
                            .stroke(Stroke::new(1.0_f32, banner_stroke))
                            .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                            .rounding(6.0)
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(tag).size(14.0).strong().color(tag_color));
                                    ui.label(RichText::new(verdict_text).size(13.5).strong().color(Color32::WHITE));
                                });

                                if calc.can_buy_with_used_owned || calc.can_buy_with_all_owned {
                                    ui.add_space(4.0);
                                    let buy_badge = if calc.can_buy_with_used_owned {
                                        format!(
                                            "💰 보유 재료(제작 투입분)만 팔아도(수수료 10% 후 {} 데카) 완제품 즉시 구매 가능!",
                                            format_number(calc.owned_materials_sell_net)
                                        )
                                    } else {
                                        format!(
                                            "💰 이 레시피의 보유 재료 전량 매각 시(수수료 10% 후 {} 데카) 완제품 구매 가능 (투입분 기준 {} 데카)",
                                            format_number(calc.all_owned_materials_sell_net),
                                            format_number(calc.owned_materials_sell_net)
                                        )
                                    };
                                    ui.label(
                                        RichText::new(buy_badge)
                                            .size(12.0)
                                            .strong()
                                            .color(Color32::from_rgb(255, 215, 80)),
                                    );
                                }
                            });

                        ui.add_space(10.0);
                        ui.separator();

                        // 필수 재료 상세 명세 테이블
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("필수 재료 최저가 및 매각(90%) 기회비용 명세")
                                    .size(14.0)
                                    .strong(),
                            );
                            ui.label(
                                RichText::new("(보유량: 내가방 + 내창고 + 공용창고 합산, 잠금 제외)")
                                    .size(11.0)
                                    .color(Color32::from_rgb(100, 200, 255)),
                            );
                        });

                        let table_height = (total_height - 270.0).max(320.0);
                        egui::ScrollArea::vertical()
                            .id_salt("craft_materials_table_scroll")
                            .drag_to_scroll(false)
                            .auto_shrink([false, false])
                            .min_scrolled_height(table_height)
                            .max_height(table_height)
                            .show(ui, |ui| {
                                egui::Grid::new("craft_ingredients_grid")
                                    .striped(true)
                                    .min_col_width(82.0)
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("재료명").strong().color(Color32::GRAY));
                                        ui.label(RichText::new("필요 수량").strong().color(Color32::GRAY));
                                        ui.label(RichText::new("보유량").strong().color(Color32::GRAY));
                                        ui.label(RichText::new("부족 수량").strong().color(Color32::GRAY));
                                        ui.label(RichText::new("최저가(단가)").strong().color(Color32::GRAY));
                                        ui.label(RichText::new("부족분 구매비").strong().color(Color32::GRAY));
                                        ui.label(RichText::new("보유분 매각(90%)").strong().color(Color32::from_rgb(120, 210, 255)));
                                        ui.end_row();

                                        for ing in &calc.ingredients {
                                            let unit_price_str = if let Some(p) = ing.unit_min_price {
                                                format!("{} 데카", format_number(p))
                                            } else {
                                                "시세없음".to_string()
                                            };

                                            let cost_str = if let Some(c) = ing.gap_cost {
                                                format!("{} 데카", format_number(c))
                                            } else {
                                                "-".to_string()
                                            };

                                            let sell_net_str = if let Some(sn) = ing.owned_sell_net {
                                                format!("{} 데카", format_number(sn))
                                            } else {
                                                "-".to_string()
                                            };

                                            ui.label(&ing.display_name);
                                            let req_str = if calc.consider_success || calc.consider_critical {
                                                format!("{}개 (기대: {}개)", ing.total_required, ing.expected_required)
                                            } else {
                                                format!("{}개", ing.total_required)
                                            };
                                            ui.label(req_str);

                                            let owned_label = ui.label(
                                                RichText::new(format!("{} 개", ing.owned_count))
                                                    .color(Color32::from_rgb(130, 200, 255))
                                                    .strong(),
                                            );
                                            owned_label.on_hover_text(format!(
                                                "내가방: {}개\n내창고: {}개\n공용창고: {}개\n(이번 제작 투입분: {}개)",
                                                ing.bag_count, ing.char_storage_count, ing.account_storage_count, ing.used_owned_count
                                            ));

                                            let shortage_str = format!("{}개", ing.shortage_count);
                                            ui.label(
                                                RichText::new(shortage_str)
                                                    .color(if ing.shortage_count > 0 {
                                                        Color32::LIGHT_RED
                                                    } else {
                                                        Color32::GREEN
                                                    }),
                                            );
                                            ui.label(unit_price_str);
                                            ui.label(
                                                RichText::new(cost_str)
                                                    .strong()
                                                    .color(Color32::from_rgb(255, 200, 80)),
                                            );
                                            ui.label(
                                                RichText::new(sell_net_str)
                                                    .strong()
                                                    .color(Color32::from_rgb(120, 210, 255)),
                                            ).on_hover_text(format!(
                                                "투입 보유분 {}개 매각 시 총액 {} 데카 (수수료 10% 공제 후 실수령)",
                                                ing.used_owned_count,
                                                ing.owned_sell_gross.map_or_else(|| "-".to_string(), format_number)
                                            ));
                                            ui.end_row();
                                        }
                                    });
                            });
                    }
                } else {
                    ui.label("제작 레시피를 선택해 주세요.");
                }
            });
        });
    }

    /// [제작] 탭 서브뷰: 전품목 보유 재료 매각(90%) vs 직접 제작 기회비용 일괄 비교
    fn view_craft_all_items_compare(&mut self, ui: &mut egui::Ui) {
        // 1. 상단 가로 통합 필터 & 옵션 바
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.job_only_filter,
                RichText::new(format!("내 직업({})", self.job_name))
                    .color(Color32::from_rgb(130, 220, 150))
                    .strong(),
            );
            ui.separator();

            ui.label(RichText::new("분류:").size(11.0).color(Color32::GRAY));
            for cat in &["전체", "해연", "잔영"] {
                if ui.selectable_label(self.craft_grade_filter == *cat, *cat).clicked() {
                    self.craft_grade_filter = cat.to_string();
                }
            }
            ui.separator();

            ui.label(RichText::new("부위:").size(11.0).color(Color32::GRAY));
            if ui.selectable_label(self.craft_slot_filter.is_none(), "전체").clicked() {
                self.craft_slot_filter = None;
            }
            if ui.selectable_label(self.craft_slot_filter == Some(EquipmentSlot::Weapon), "무기").clicked() {
                self.craft_slot_filter = Some(EquipmentSlot::Weapon);
            }
            if ui.selectable_label(self.craft_slot_filter == Some(EquipmentSlot::Armor), "방어구").clicked() {
                self.craft_slot_filter = Some(EquipmentSlot::Armor);
            }
            if ui.selectable_label(self.craft_slot_filter == Some(EquipmentSlot::Accessory), "장신구").clicked() {
                self.craft_slot_filter = Some(EquipmentSlot::Accessory);
            }
            ui.separator();

            ui.label("검색:");
            ui.add(egui::TextEdit::singleline(&mut self.craft_search_query).desired_width(120.0));
            ui.separator();

            if ui.button(" - ").clicked() {
                self.craft_quantity = (self.craft_quantity - 1).max(1);
                self.recalculate_cost();
                self.recalculate_all_recipes();
            }
            ui.label(RichText::new(format!("{}회", self.craft_quantity)).strong());
            if ui.button(" + ").clicked() {
                self.craft_quantity = (self.craft_quantity + 1).min(99);
                self.recalculate_cost();
                self.recalculate_all_recipes();
            }

            if ui.checkbox(&mut self.craft_consider_success, "성공률").changed() {
                self.recalculate_cost();
                self.recalculate_all_recipes();
            }
            if ui.checkbox(&mut self.craft_consider_critical, "대성공").changed() {
                self.recalculate_cost();
                self.recalculate_all_recipes();
            }
        });

        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("정렬:").strong().color(Color32::LIGHT_GRAY));
            let sort_opts = [
                (AllCraftSortMode::BuyAdvantage, "🛒 매각 후 완제품 구매 유리순"),
                (AllCraftSortMode::CraftAdvantage, "🔨 보유재료 직접 제작 유리순"),
                (AllCraftSortMode::SellSurplus, "💰 매각 잉여금순"),
            ];
            for (mode, label) in sort_opts {
                let active = self.all_craft_sort_mode == mode;
                if ui
                    .selectable_label(
                        active,
                        RichText::new(label).color(if active { Color32::from_rgb(255, 215, 0) } else { Color32::GRAY }),
                    )
                    .clicked()
                {
                    self.all_craft_sort_mode = mode;
                }
            }

            if self.is_calculating_all {
                ui.label(RichText::new("계산 중...").size(11.0).color(Color32::YELLOW));
            }
        });

        ui.add_space(6.0);

        // 2. 필터링 & 정렬 (시세 미수집/매물 없음은 항상 최하단 고정)
        let query = self.craft_search_query.trim().to_lowercase();
        let job_filter = self.job_only_filter;
        let current_job = self.job_name.clone();
        let grade_filter = self.craft_grade_filter.clone();
        let slot_filter = self.craft_slot_filter;

        let mut rows: Vec<AllRecipeComparisonRow> = self
            .all_recipes_comparison
            .iter()
            .filter(|r| {
                if job_filter && !is_job_equipment(&current_job, &r.display_name) {
                    return false;
                }
                if grade_filter != "전체" && !r.display_name.contains(&grade_filter) {
                    return false;
                }
                if let Some(target_slot) = slot_filter {
                    if get_equipment_slot(&r.display_name) != target_slot {
                        return false;
                    }
                }
                if !query.is_empty() && !r.display_name.to_lowercase().contains(&query) {
                    return false;
                }
                true
            })
            .cloned()
            .collect();

        rows.sort_by(|a, b| {
            let a_valid = !a.has_missing_prices && a.craft_advantage_over_sell_buy.is_some();
            let b_valid = !b.has_missing_prices && b.craft_advantage_over_sell_buy.is_some();
            if a_valid != b_valid {
                return b_valid.cmp(&a_valid); // 유효 항목 우선, None/미수집은 항상 최하단
            }
            match self.all_craft_sort_mode {
                AllCraftSortMode::BuyAdvantage => {
                    // advantage가 더 음수일수록(매각 후 구매 이득이 클수록) 먼저
                    let va = a.craft_advantage_over_sell_buy.unwrap_or(i64::MAX);
                    let vb = b.craft_advantage_over_sell_buy.unwrap_or(i64::MAX);
                    va.cmp(&vb).then_with(|| a.display_name.cmp(&b.display_name))
                }
                AllCraftSortMode::CraftAdvantage => {
                    let va = a.craft_advantage_over_sell_buy.unwrap_or(i64::MIN);
                    let vb = b.craft_advantage_over_sell_buy.unwrap_or(i64::MIN);
                    vb.cmp(&va).then_with(|| a.display_name.cmp(&b.display_name))
                }
                AllCraftSortMode::SellSurplus => {
                    let va = a.owned_sell_surplus.unwrap_or(i64::MIN);
                    let vb = b.owned_sell_surplus.unwrap_or(i64::MIN);
                    vb.cmp(&va).then_with(|| a.display_name.cmp(&b.display_name))
                }
            }
        });

        // 3. 상단 3대 요약 KPI 카드
        let can_buy_used_count = rows.iter().filter(|r| r.can_buy_with_used_owned).count();
        let can_buy_all_count = rows.iter().filter(|r| r.can_buy_with_all_owned).count();
        let buy_better_count = rows.iter().filter(|r| r.status_code == 2 || r.status_code == 3).count();
        let craft_better_count = rows.iter().filter(|r| r.status_code == 1).count();
        let top_surplus = rows
            .iter()
            .filter(|r| r.can_buy_with_used_owned)
            .max_by_key(|r| r.owned_sell_surplus.unwrap_or(i64::MIN));

        ui.columns(3, |cols| {
            cols[0].group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("💰 보유재료 매각만으로 구매 가능").size(12.0).color(Color32::from_rgb(255, 215, 80)));
                ui.label(
                    RichText::new(format!("{}개 (전량 매각 시 {}개)", can_buy_used_count, can_buy_all_count))
                        .size(16.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                if let Some(top) = top_surplus {
                    ui.label(
                        RichText::new(format!("최대 잉여: {} (+{} 데카)", top.display_name, format_number(top.owned_sell_surplus.unwrap_or(0))))
                            .size(10.5)
                            .color(Color32::from_rgb(110, 230, 140)),
                    );
                } else {
                    ui.label(RichText::new("투입 보유 재료 90% 매각액 >= 완제품가").size(10.5).color(Color32::GRAY));
                }
            });

            cols[1].group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("🛒 재료 매각 후 완제품 구매 유리").size(12.0).color(Color32::from_rgb(110, 220, 255)));
                ui.label(
                    RichText::new(format!("{}개 품목", buy_better_count))
                        .size(16.0)
                        .strong()
                        .color(Color32::from_rgb(110, 220, 255)),
                );
                ui.label(RichText::new("재료를 90%에 팔고 완제품을 사는 게 더 저렴").size(10.5).color(Color32::GRAY));
            });

            cols[2].group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("🔨 보유재료로 직접 제작 유리").size(12.0).color(Color32::from_rgb(110, 235, 140)));
                ui.label(
                    RichText::new(format!("{}개 품목", craft_better_count))
                        .size(16.0)
                        .strong()
                        .color(Color32::from_rgb(110, 235, 140)),
                );
                ui.label(RichText::new("수수료 10% 감안 시 보유재료로 직접 제작 추천").size(10.5).color(Color32::GRAY));
            });
        });

        ui.add_space(8.0);

        // 4. 전품목 비교 테이블
        let mut jump_to_recipe: Option<String> = None;
        let table_height = (ui.available_height() - 12.0).max(320.0);

        egui::ScrollArea::vertical()
            .id_salt("craft_all_compare_scroll")
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .min_scrolled_height(table_height)
            .max_height(table_height)
            .show(ui, |ui| {
                egui::Grid::new("craft_all_compare_grid")
                    .striped(true)
                    .min_col_width(80.0)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("품목명 (클릭 상세)").strong().color(Color32::LIGHT_GRAY));
                        ui.label(RichText::new("완제품 최저가").strong().color(Color32::LIGHT_BLUE));
                        ui.label(RichText::new("투입재료 매각(90%)").strong().color(Color32::from_rgb(120, 210, 255)));
                        ui.label(RichText::new("부족분 구매비").strong().color(Color32::from_rgb(250, 190, 60)));
                        ui.label(RichText::new("매각후 구매 순부담").strong().color(Color32::WHITE));
                        ui.label(RichText::new("매각만으로 구매?").strong().color(Color32::from_rgb(255, 215, 80)));
                        ui.label(RichText::new("추천 & 실질 차액").strong().color(Color32::WHITE));
                        ui.end_row();

                        for row in &rows {
                            if ui.selectable_label(false, RichText::new(&row.display_name).strong()).clicked() {
                                jump_to_recipe = Some(row.display_name.clone());
                            }

                            let prod_str = row.product_total_market_price.map_or_else(|| "매물없음".to_string(), |p| format!("{} 데카", format_number(p)));
                            ui.label(RichText::new(prod_str).color(Color32::LIGHT_BLUE));

                            ui.label(
                                RichText::new(format!("{} 데카", format_number(row.owned_materials_sell_net)))
                                    .color(Color32::from_rgb(120, 210, 255)),
                            ).on_hover_text(format!("보유 재고 전량 매각 시: {} 데카", format_number(row.all_owned_materials_sell_net)));

                            ui.label(
                                RichText::new(format!("{} 데카", format_number(row.user_inventory_gap_cost)))
                                    .color(Color32::from_rgb(250, 190, 60)),
                            );

                            let net_buy_str = match row.buy_after_selling_net_cost {
                                Some(nb) if nb <= 0 => format!("+{} 남음", format_number(-nb)),
                                Some(nb) => format!("{} 데카", format_number(nb)),
                                None => "-".to_string(),
                            };
                            ui.label(net_buy_str);

                            let buyable_label = if row.can_buy_with_used_owned {
                                RichText::new("✅ 투입분만 가능").color(Color32::from_rgb(255, 215, 0)).strong()
                            } else if row.can_buy_with_all_owned {
                                RichText::new("⭕ 전량 매각 시 가능").color(Color32::from_rgb(130, 220, 255))
                            } else {
                                RichText::new("불가").color(Color32::GRAY)
                            };
                            ui.label(buyable_label);

                            let rec_label = if row.has_missing_prices || row.craft_advantage_over_sell_buy.is_none() {
                                RichText::new("⚪ 시세 미수집/매물없음").color(Color32::GRAY)
                            } else {
                                let adv = row.craft_advantage_over_sell_buy.unwrap_or(0);
                                if adv > 0 {
                                    RichText::new(format!("🔨 직접 제작 (+{} 데카 유리)", format_number(adv)))
                                        .color(Color32::from_rgb(110, 235, 140))
                                        .strong()
                                } else if adv < 0 {
                                    RichText::new(format!("🛒 매각·구매 ({} 데카 저렴)", format_number(-adv)))
                                        .color(Color32::from_rgb(110, 220, 255))
                                        .strong()
                                } else {
                                    RichText::new("⚖️ 동일").color(Color32::LIGHT_GRAY)
                                }
                            };
                            ui.label(rec_label).on_hover_text(&row.recommendation);

                            ui.end_row();
                        }
                    });
            });

        if let Some(target_name) = jump_to_recipe {
            if let Some(rec) = self.all_recipes.iter().find(|r| r.display_name == target_name).cloned() {
                self.selected_recipe = Some(rec);
                self.craft_view_mode = CraftViewMode::SingleDetail;
                self.recalculate_cost();
            }
        }
    }

    /// 필터 조건에 맞는 첫 번째 레시피 선택
    fn select_first_filtered_recipe(&mut self) {
        let job_filter = self.job_only_filter;
        let current_job = self.job_name.clone();
        let grade_filter = self.craft_grade_filter.clone();
        let slot_filter = self.craft_slot_filter;

        if let Some(rec) = self.all_recipes.iter().find(|r| {
            if job_filter && !is_job_equipment(&current_job, &r.display_name) {
                return false;
            }
            if grade_filter != "전체" && !r.display_name.contains(&grade_filter) {
                return false;
            }
            if let Some(target_slot) = slot_filter {
                if get_equipment_slot(&r.display_name) != target_slot {
                    return false;
                }
            }
            true
        }) {
            self.selected_recipe = Some(rec.clone());
            self.recalculate_cost();
        }
    }

    /// [플래너] 내 관심 장비 찜 & 스펙업 총 견적 대시보드 뷰 렌더링
    fn view_timing_analysis(&mut self, ui: &mut egui::Ui) {
        let period_label = if self.period_days == 0 {
            "전체 기간".to_string()
        } else {
            format!("최근 {}일", self.period_days)
        };
        egui::ScrollArea::vertical()
            .id_salt("specup_planner_scroll")
            .show(ui, |ui| {
                ui.add_space(8.0);

                // 1. 상단 타이틀 배너 (실전 스펙업 플래너 특화)
                egui::Frame::none()
                    .fill(Color32::from_rgb(22, 27, 34))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(48, 54, 61)))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("⭐").size(24.0));
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("마비노기 모바일 내 관심 장비 찜 & 스펙업 총 견적 플래너")
                                        .size(16.0)
                                        .strong()
                                        .color(Color32::from_rgb(255, 215, 80)),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "내가 찜해둔 무기, 방어구, 장신구의 실시간 최저가와 {} 가격 범위를 추적하고, 목표 풀세트를 맞추는 데 필요한 총비용(데카) 견적을 실시간으로 산출합니다.",
                                        period_label
                                    ))
                                        .size(12.0)
                                        .color(Color32::from_rgb(180, 190, 205)),
                                );
                            });
                        });
                    });

                ui.add_space(10.0);

                let fav_items = self.get_group_items(ItemGroup::Favorites);

                // 찜한 품목이 없는 경우 (Empty State 안내 박스)
                if fav_items.is_empty() {
                    egui::Frame::none()
                        .fill(Color32::from_rgb(20, 24, 32))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(50, 60, 75)))
                        .rounding(8.0)
                        .inner_margin(24.0)
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("⭐").size(40.0));
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("아직 찜한 장비나 아이템이 없습니다!")
                                        .size(18.0)
                                        .strong()
                                        .color(Color32::from_rgb(255, 215, 80)),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("1번째 [시세] 탭이나 [내 직업 장비] 목록에서 내가 맞추고 싶은 무기, 방어구, 장신구 옆의 '☆' 버튼을 눌러보세요.")
                                        .size(13.0)
                                        .color(Color32::LIGHT_GRAY),
                                );
                                ui.label(
                                    RichText::new("찜한 장비들의 풀세트 스펙업 총 견적과 최저가 바닥권 도달 여부를 한눈에 계산해 드립니다.")
                                        .size(13.0)
                                        .color(Color32::from_rgb(160, 180, 205)),
                                );
                                ui.add_space(14.0);
                                if ui.button(RichText::new("  👉 [시세] 탭으로 이동하여 내 직업 장비 둘러보기  ").size(14.0).strong().color(Color32::WHITE)).clicked() {
                                    self.active_tab = MainTab::MarketPrices;
                                    self.selected_group = ItemGroup::MyJob;
                                    let items = self.get_group_items(ItemGroup::MyJob);
                                    if let Some(first) = items.first() {
                                        self.selected_item = first.clone();
                                    }
                                }
                            });
                        });
                    return;
                }

                // 찜 품목 데이터 모델 및 견적 집계
                struct FavRow {
                    name: String,
                    cur_price: Option<i64>,
                    min_7d: Option<i64>,
                    max_7d: Option<i64>,
                    status_label: &'static str,
                    status_color: Color32,
                    diff_min_str: String,
                    has_recipe: bool,
                }

                let mut rows: Vec<FavRow> = Vec::new();
                let mut total_current_cost: i64 = 0;
                let mut total_optimal_cost: i64 = 0;
                let mut priced_count = 0;

                for name in &fav_items {
                    let cur_price = self.get_cached_price(name);
                    let (min_7d, max_7d) = self.get_period_min_max(name);

                    if let Some(p) = cur_price {
                        total_current_cost += p;
                        priced_count += 1;
                    }
                    if let Some(min_p) = min_7d {
                        total_optimal_cost += min_p;
                    } else if let Some(p) = cur_price {
                        total_optimal_cost += p;
                    }

                    // 시세 상태 판정 (🟢바닥권 / 🔴최고점 / 🟠적정시세)
                    let (status_label, status_color) = if let (Some(cur), Some(min), Some(max)) = (cur_price, min_7d, max_7d) {
                        if cur <= min || cur <= (min as f64 * 1.02) as i64 {
                            ("🟢 바닥권 도달 (득템 찬스!)", Color32::from_rgb(100, 235, 120))
                        } else if cur >= (max as f64 * 0.98) as i64 {
                            ("🔴 최근 최고점 (매수 주의)", Color32::from_rgb(255, 120, 120))
                        } else {
                            ("🟠 적정 시세 횡보", Color32::from_rgb(250, 190, 80))
                        }
                    } else if cur_price.is_some() {
                        ("🟠 데이터 수집 중", Color32::from_rgb(200, 200, 200))
                    } else {
                        ("⚪ 시세 수집 대기", Color32::GRAY)
                    };

                    // 7일 최저가 대비 변동폭
                    let diff_min_str = if let (Some(cur), Some(min)) = (cur_price, min_7d) {
                        if cur <= min {
                            "최저가 동결".to_string()
                        } else {
                            let diff = cur - min;
                            let ratio = if min > 0 { (diff as f64 / min as f64) * 100.0 } else { 0.0 };
                            format!("+{} 데카 (+{:.1}%)", format_number(diff), ratio)
                        }
                    } else {
                        "-".to_string()
                    };

                    // 레시피 존재 여부 (ZZ 양방향 호환)
                    let has_recipe = self.all_recipes.iter().any(|r| {
                        r.display_name == *name || r.display_name == alt_zz_name(name)
                    });

                    rows.push(FavRow {
                        name: name.clone(),
                        cur_price,
                        min_7d,
                        max_7d,
                        status_label,
                        status_color,
                        diff_min_str,
                        has_recipe,
                    });
                }

                // 2. 상단 3대 스펙업 KPI 카드
                let total_fav_count = fav_items.len();
                let saving_potential = (total_current_cost - total_optimal_cost).max(0);
                let saving_ratio = if total_current_cost > 0 {
                    (saving_potential as f64 / total_current_cost as f64) * 100.0
                } else {
                    0.0
                };

                ui.columns(4, |cols| {
                    cols[0].group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("⭐ 찜한 목표 장비 수").size(12.0).color(Color32::from_rgb(255, 215, 80)));
                        ui.label(RichText::new(format!("{} 개 품목", total_fav_count)).size(18.0).strong().color(Color32::WHITE));
                        ui.label(RichText::new(format!("* 실시간 시세 반영: {}/{}개 품목", priced_count, total_fav_count)).size(10.0).color(Color32::GRAY));
                    });
                    cols[1].group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("💰 풀세트 스펙업 총 견적 (현재 최저가)").size(12.0).color(Color32::from_rgb(250, 180, 40)));
                        ui.label(RichText::new(format!("{} 데카", format_number(total_current_cost))).size(18.0).strong().color(Color32::from_rgb(250, 190, 80)));
                        ui.label(RichText::new("현재 마켓 최저가로 풀세트 구매 시 총비용").size(10.0).color(Color32::GRAY));
                    });
                    cols[2].group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(format!("🎯 {} 최저가 기준 최적 견적", period_label)).size(12.0).color(Color32::from_rgb(100, 235, 120)));
                        ui.label(RichText::new(format!("{} 데카 (-{:.1}%)", format_number(total_optimal_cost), saving_ratio)).size(18.0).strong().color(Color32::from_rgb(100, 235, 120)));
                        ui.label(RichText::new(format!("바닥권 매수 시 약 {} 데카 절약 가능", format_number(saving_potential))).size(10.0).color(Color32::GRAY));
                    });
                    cols[3].group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("💳 보유 데카 잔액").size(12.0).color(Color32::from_rgb(130, 210, 255)));
                        if let Some(deca) = self.deca_balance {
                            ui.label(
                                RichText::new(format!("{} 데카", format_number(deca)))
                                    .size(18.0)
                                    .strong()
                                    .color(Color32::from_rgb(130, 210, 255)),
                            );
                            let diff = deca - total_current_cost;
                            let (diff_text, diff_color) = if diff >= 0 {
                                (
                                    format!("현재 견적 대비 +{} 데카 여유", format_number(diff)),
                                    Color32::from_rgb(100, 235, 120),
                                )
                            } else {
                                (
                                    format!("현재 견적 대비 {} 데카 부족", format_number(-diff)),
                                    Color32::from_rgb(255, 130, 130),
                                )
                            };
                            ui.label(RichText::new(diff_text).size(10.0).color(diff_color));
                        } else {
                            ui.label(RichText::new("미연동").size(18.0).strong().color(Color32::GRAY));
                            ui.label(RichText::new("AI 커넥터 연결 시 자동 조회").size(10.0).color(Color32::GRAY));
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let sync_btn_text = if self.is_syncing_game_favorites {
                        "인게임 즐겨찾기 동기화 중..."
                    } else {
                        "🔄 인게임 즐겨찾기 동기화"
                    };
                    if ui
                        .add_enabled(
                            !self.is_syncing_game_favorites,
                            egui::Button::new(RichText::new(sync_btn_text).size(12.0).strong()),
                        )
                        .on_hover_text("인게임 마켓 즐겨찾기 목록을 MobiMarket 찜 및 모니터링 목록에 단방향 병합합니다")
                        .clicked()
                    {
                        self.sync_game_favorites();
                    }
                    if let Some(msg) = &self.game_favorites_sync_msg {
                        ui.label(RichText::new(msg).size(11.5).color(Color32::from_rgb(170, 210, 255)));
                    }
                });

                ui.add_space(10.0);

                // 3. 찜한 장비 정밀 데이터 테이블
                let mut fav_to_toggle: Option<String> = None;
                let mut recipe_to_jump: Option<String> = None;

                egui::Frame::none()
                    .fill(Color32::from_rgb(20, 24, 32))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 48, 60)))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        egui::Grid::new("specup_fav_grid")
                            .striped(true)
                            .min_col_width(70.0)
                            .spacing([12.0, 7.0])
                            .show(ui, |ui| {
                                // 헤더
                                ui.label(RichText::new("해제").strong().color(Color32::LIGHT_GRAY));
                                ui.label(RichText::new("품목명").strong().color(Color32::LIGHT_GRAY));
                                ui.label(RichText::new("현재 최저가").strong().color(Color32::from_rgb(250, 180, 40)));
                                ui.label(RichText::new(format!("{} 가격 범위", period_label)).strong().color(Color32::LIGHT_GRAY));
                                ui.label(RichText::new("현재 시세 상태").strong().color(Color32::WHITE));
                                ui.label(RichText::new(format!("{} 최저가 대비 변동", period_label)).strong().color(Color32::from_rgb(160, 200, 255)));
                                ui.label(RichText::new("제작 계산").strong().color(Color32::from_rgb(255, 215, 0)));
                                ui.end_row();

                                for row in &rows {
                                    // 1. 찜 해제 버튼
                                    if ui.button(RichText::new("★").color(Color32::from_rgb(255, 215, 0)).size(13.0))
                                        .on_hover_text("클릭 시 찜 목록에서 해제")
                                        .clicked()
                                    {
                                        fav_to_toggle = Some(row.name.clone());
                                    }

                                    // 2. 품목명
                                    ui.label(RichText::new(&row.name).strong());

                                    // 3. 현재 최저가
                                    let cur_str = if let Some(p) = row.cur_price {
                                        format!("{} 데카", format_number(p))
                                    } else {
                                        "시세없음".to_string()
                                    };
                                    ui.label(RichText::new(cur_str).color(Color32::from_rgb(250, 180, 40)).strong());

                                    // 4. 최근 7일 가격 범위
                                    let range_str = if let (Some(min), Some(max)) = (row.min_7d, row.max_7d) {
                                        format!("{} ~ {}", format_number(min), format_number(max))
                                    } else {
                                        "-".to_string()
                                    };
                                    ui.label(RichText::new(range_str).color(Color32::from_rgb(160, 175, 195)));

                                    // 5. 시세 상태
                                    ui.label(RichText::new(row.status_label).color(row.status_color).strong());

                                    // 6. 7일 최저가 대비 변동
                                    ui.label(RichText::new(&row.diff_min_str).color(Color32::from_rgb(160, 200, 255)));

                                    // 7. 제작 계산기 바로가기
                                    if row.has_recipe {
                                        if ui.button(RichText::new("🔨 제작비 비교").size(11.0).strong().color(Color32::WHITE))
                                            .on_hover_text("2번째 [제작] 탭으로 이동하여 내 인벤토리 재료 차감 실구매액 계산")
                                            .clicked()
                                        {
                                            recipe_to_jump = Some(row.name.clone());
                                        }
                                    } else {
                                        ui.add_enabled(
                                            false,
                                            egui::Button::new(RichText::new("제작 불가").size(10.0).color(Color32::DARK_GRAY)),
                                        ).on_hover_text("제작 레시피가 없는 드롭/상자 전용 완제품입니다");
                                    }

                                    ui.end_row();
                                }
                            });
                    });

                // 찜 해제 처리
                if let Some(target_fav) = fav_to_toggle {
                    self.toggle_favorite(&target_fav);
                }

                // 제작비 계산기로 이동 처리
                if let Some(jump_name) = recipe_to_jump {
                    let matched_recipe = self.all_recipes.iter().find(|r| {
                        r.display_name == jump_name || r.display_name == alt_zz_name(&jump_name)
                    }).cloned();

                    if let Some(rec) = matched_recipe {
                        self.selected_recipe = Some(rec);
                        self.recalculate_cost();
                        self.active_tab = MainTab::CraftCalculator;
                    }
                }

                ui.add_space(16.0);
            });
    }

    /// 탭 4: 가공 제작재료 데카벌이 & 시급 계산기 뷰 렌더링
    fn view_material_profit_calculator(&mut self, ui: &mut egui::Ui) {
        if self.material_profit_dirty {
            let mut results = MaterialProfitCalculator::calculate(
                &self.latest_prices,
                &self.custom_material_durations,
            );

            // 1. 유저 정렬 모드 반영
            match self.material_sort_mode {
                MaterialSortMode::Secondary => {
                    results.sort_by(|a, b| {
                        let pb = b.profit_secondary.or(b.profit_primary).unwrap_or(i64::MIN);
                        let pa = a.profit_secondary.or(a.profit_primary).unwrap_or(i64::MIN);
                        pb.cmp(&pa)
                    });
                }
                MaterialSortMode::Primary => {
                    results.sort_by(|a, b| {
                        let pb = b.profit_primary.unwrap_or(i64::MIN);
                        let pa = a.profit_primary.unwrap_or(i64::MIN);
                        pb.cmp(&pa)
                    });
                }
                MaterialSortMode::Hourly => {
                    results.sort_by(|a, b| {
                        let hb = b.hourly_secondary.or(b.hourly_primary).unwrap_or(i64::MIN);
                        let ha = a.hourly_secondary.or(a.hourly_primary).unwrap_or(i64::MIN);
                        hb.cmp(&ha)
                    });
                }
            }

            self.material_profit_cache = results;
            self.material_profit_dirty = false;
        }
        let results = self.material_profit_cache.clone();

        // 선택된 품목 기본값 보장 (첫 번째 항목)
        if self.selected_material_name.is_none() || !results.iter().any(|r| Some(&r.name) == self.selected_material_name.as_ref()) {
            if let Some(first) = results.first() {
                self.selected_material_name = Some(first.name.clone());
            }
        }

        egui::ScrollArea::vertical()
            .id_salt("material_profit_scroll")
            .show(ui, |ui| {
                ui.add_space(8.0);

                // 1. 상단 타이틀 배너
                egui::Frame::none()
                    .fill(Color32::from_rgb(22, 27, 34))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(48, 54, 61)))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("💰").size(24.0));
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("마비노기 모바일 가공 제작재료 데카벌이 플래너 (2-Track 원가 분석)")
                                        .size(16.0)
                                        .strong()
                                        .color(Color32::from_rgb(120, 230, 140)),
                                );
                                ui.label(
                                    RichText::new("거래소 판매 수수료 10% 자동 공제(실수령 90%) 기준! 1차 재료 직구매(최소 시간) vs 2차 재료 자체 가공(노력 투자)의 순익과 수수료 적자 함정을 분석합니다.")
                                        .size(12.0)
                                        .color(Color32::from_rgb(180, 190, 205)),
                                );
                            });
                        });
                    });

                // v1.3.0: 인게임 가공 대기열 요약 배너 (get_altering_works)
                if let Some(works) = &self.altering_works {
                    if !works.works.is_empty() {
                        ui.add_space(6.0);
                        let mut by_facility: std::collections::BTreeMap<&str, (usize, usize, Option<i64>)> =
                            std::collections::BTreeMap::new();
                        for w in &works.works {
                            let entry = by_facility
                                .entry(w.facility_name.as_str())
                                .or_insert((0, 0, None));
                            if w.is_completed {
                                entry.0 += 1;
                            } else {
                                entry.1 += 1;
                                entry.2 = Some(
                                    entry
                                        .2
                                        .map_or(w.remaining_seconds, |m| m.min(w.remaining_seconds)),
                                );
                            }
                        }

                        egui::Frame::none()
                            .fill(Color32::from_rgb(26, 36, 48))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(70, 130, 180)))
                            .rounding(6.0)
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "🏭 가공 대기열 현황 (수령 가능 {}건):",
                                            works.completed_count
                                        ))
                                        .size(12.0)
                                        .strong()
                                        .color(Color32::from_rgb(120, 230, 140)),
                                    );
                                    for (facility, (done_cnt, run_cnt, min_rem)) in by_facility {
                                        let mut parts = Vec::new();
                                        if done_cnt > 0 {
                                            parts.push(format!("완료 {}건", done_cnt));
                                        }
                                        if run_cnt > 0 {
                                            if let Some(rem) = min_rem {
                                                parts.push(format!("진행 {}건(최소 {})", run_cnt, format_duration_short(rem)));
                                            } else {
                                                parts.push(format!("진행 {}건", run_cnt));
                                            }
                                        }
                                        ui.label(
                                            RichText::new(format!("[{}: {}]", facility, parts.join(", ")))
                                                .size(11.5)
                                                .color(if done_cnt > 0 {
                                                    Color32::from_rgb(255, 220, 100)
                                                } else {
                                                    Color32::LIGHT_GRAY
                                                }),
                                        );
                                    }
                                });
                            });
                    }
                }

                ui.add_space(8.0);

                // 2. 상단 인터랙티브 컨트롤 바 (정렬 토글 + 생산 수량 슬라이더)
                ui.horizontal(|ui| {
                    ui.label(RichText::new("정렬 기준:").strong().color(Color32::LIGHT_GRAY));

                    let sort_options = [
                        (MaterialSortMode::Secondary, "👑 [루트 B] 자체 가공 순익순"),
                        (MaterialSortMode::Primary, "⚡ [루트 A] 1차 직구매 순익순"),
                        (MaterialSortMode::Hourly, "⏱️ 시간당 시급순"),
                    ];
                    for (mode, label) in sort_options {
                        let is_active = self.material_sort_mode == mode;
                        let text = RichText::new(label).color(if is_active {
                            Color32::from_rgb(255, 215, 0)
                        } else {
                            Color32::GRAY
                        }).strong();
                        if ui.selectable_label(is_active, text).clicked() {
                            self.material_sort_mode = mode;
                            self.material_profit_dirty = true;
                        }
                    }

                    ui.separator();

                    ui.label(RichText::new("생산 수량:").strong().color(Color32::LIGHT_GRAY));
                    ui.add(egui::Slider::new(&mut self.material_batch_count, 10..=1000).suffix("개"));
                });

                ui.add_space(10.0);

                // 3. 상단 3대 KPI 카드 (노력 vs 순익 경중 평가)
                let top_secondary = results.iter().max_by_key(|r| r.profit_secondary.unwrap_or(i64::MIN));
                let top_primary = results.iter().filter(|r| !r.is_primary_loss).max_by_key(|r| r.profit_primary.unwrap_or(i64::MIN));
                let loss_count = results.iter().filter(|r| r.is_primary_loss).count();

                let batch_count = self.material_batch_count as i64;

                ui.columns(3, |cols| {
                    cols[0].group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("🔥 [루트 B] 자체 가공 최고 수익 (노력 투자 1위)").size(12.0).color(Color32::from_rgb(255, 120, 120)));
                        if let Some(top) = top_secondary {
                            let sec_profit = top.profit_secondary.unwrap_or(0);
                            ui.label(RichText::new(format!("{} (+{} 데카/1회)", top.name, format_number(sec_profit))).size(16.0).strong().color(Color32::from_rgb(255, 90, 90)));
                            let sec_name = top.secondary_ing_name.unwrap_or("-");
                            ui.label(RichText::new(format!("2차 재료 [{}] 자체 가공 시 극대화", sec_name)).size(10.5).color(Color32::GRAY));
                        } else {
                            ui.label(RichText::new("시세 분석 중").size(16.0).color(Color32::GRAY));
                            ui.label(RichText::new("거래소 데이터 대기").size(10.0).color(Color32::DARK_GRAY));
                        }
                    });

                    cols[1].group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("⚡ [루트 A] 1차 직구매 최고 효율 (최소 노력/간편)").size(12.0).color(Color32::from_rgb(120, 220, 255)));
                        if let Some(top_p) = top_primary {
                            let pri_profit = top_p.profit_primary.unwrap_or(0);
                            ui.label(RichText::new(format!("{} (+{} 데카/1회)", top_p.name, format_number(pri_profit))).size(16.0).strong().color(Color32::from_rgb(100, 215, 255)));
                            ui.label(RichText::new(format!("재료 [{}] 즉시 매입 가공 가능", top_p.primary_ing_name)).size(10.5).color(Color32::GRAY));
                        } else {
                            ui.label(RichText::new("직구매 흑자 품목 없음").size(16.0).color(Color32::GRAY));
                            ui.label(RichText::new("모든 완제품 직구매 손해").size(10.0).color(Color32::DARK_GRAY));
                        }
                    });

                    cols[2].group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("⚠️ 직구매 적자 주의 품목").size(12.0).color(Color32::from_rgb(255, 180, 80)));
                        ui.label(RichText::new(format!("{}개 품목", loss_count)).size(16.0).strong().color(Color32::from_rgb(255, 160, 60)));
                        ui.label(RichText::new("1차 재료 직구매 시 수수료로 손해 (자체 가공 필수!)").size(10.5).color(Color32::GRAY));
                    });
                });

                ui.add_space(10.0);

                // 4. 단일 종합 가공 데카벌이 분석 그리드
                let mut newly_selected = None;
                let mut item_to_toggle_fav_from_material: Option<String> = None;

                egui::Frame::none()
                    .fill(Color32::from_rgb(20, 24, 32))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 48, 60)))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        egui::Grid::new("material_profit_grid_unified")
                            .striped(true)
                            .min_col_width(70.0)
                            .spacing([12.0, 7.0])
                            .show(ui, |ui| {
                                // 헤더
                                ui.label(RichText::new("찜 / 품목명 (클릭 상세)").strong().color(Color32::LIGHT_GRAY));
                                ui.label(RichText::new("산출량").strong().color(Color32::LIGHT_GRAY));
                                ui.label(RichText::new("거래소 판매가").strong().color(Color32::from_rgb(250, 180, 40)));
                                ui.label(RichText::new("실수령액 (90%)").strong().color(Color32::from_rgb(180, 230, 160)));
                                ui.label(RichText::new("⚡ [루트 A] 1차 직구매 순익").strong().color(Color32::from_rgb(120, 220, 255)));
                                ui.label(RichText::new("🔥 [루트 B] 2차 자체 가공 순익").strong().color(Color32::from_rgb(255, 120, 120)));
                                ui.label(RichText::new(format!("목표 {}개 자체 순익", batch_count)).strong().color(Color32::WHITE));
                                ui.label(RichText::new("추천 제작 전략").strong().color(Color32::WHITE));
                                ui.end_row();

                                for row in &results {
                                    let is_selected = self.selected_material_name.as_deref() == Some(&row.name);
                                    let is_fav = self.is_favorite(&row.name);

                                    // 1. 찜 토글 & 품목명
                                    ui.horizontal(|ui| {
                                        let (fav_icon, fav_color) = if is_fav {
                                            ("★", Color32::from_rgb(255, 215, 0))
                                        } else {
                                            ("☆", Color32::from_rgb(120, 130, 145))
                                        };
                                        if ui.selectable_label(false, RichText::new(fav_icon).color(fav_color))
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(if is_fav { "찜 해제" } else { "⭐ 찜 목록에 추가 (자동 모니터링)" })
                                            .clicked()
                                        {
                                            item_to_toggle_fav_from_material = Some(row.name.clone());
                                        }

                                        let name_text = if is_selected {
                                            RichText::new(format!("▶ {}", row.name)).color(Color32::from_rgb(255, 215, 0)).strong()
                                        } else {
                                            RichText::new(&row.name).strong()
                                        };
                                        if ui.selectable_label(is_selected, name_text).clicked() {
                                            newly_selected = Some(row.name.clone());
                                        }
                                    });

                                    // 2. 산출량
                                    ui.label(RichText::new(format!("{}개", row.produced_per_craft)).color(Color32::GRAY));

                                    // 3. 거래소 판매가
                                    let market_str = if let Some(p) = row.market_price {
                                        format!("{} 데카", format_number(p))
                                    } else {
                                        "시세없음".to_string()
                                    };
                                    ui.label(RichText::new(market_str).color(Color32::from_rgb(250, 180, 40)).strong());

                                    // 4. 실수령액 (90%)
                                    let rev_str = if let Some(rev) = row.revenue_net {
                                        format!("{} 데카", format_number(rev))
                                    } else {
                                        "-".to_string()
                                    };
                                    ui.label(RichText::new(rev_str).color(Color32::from_rgb(180, 230, 160)));

                                    // 5. [루트 A] 1차 직구매 순익 (툴팁: 1차 재료비)
                                    let (pri_str, pri_color, pri_tip) = if let Some(net1) = row.profit_primary {
                                        let c_str = format_signed_number(net1);
                                        let color = if net1 > 0 {
                                            Color32::from_rgb(100, 235, 120)
                                        } else {
                                            Color32::from_rgb(255, 90, 90)
                                        };
                                        let tip = format!("• 1차 원재료: {} x {}개 (투입비용: {} 데카)\n• 실수령액: {} 데카\n• 순마진: {} 데카",
                                            row.primary_ing_name, row.primary_ing_qty, format_number(row.primary_cost.unwrap_or(0)),
                                            format_number(row.revenue_net.unwrap_or(0)), format_signed_number(net1));
                                        (c_str, color, tip)
                                    } else {
                                        ("-".to_string(), Color32::GRAY, "시세 미수집".to_string())
                                    };
                                    ui.label(RichText::new(pri_str).strong().color(pri_color))
                                        .on_hover_text(pri_tip);

                                    // 6. [루트 B] 2차 자체 가공 순익 (툴팁: 2차 재료비 및 가공 단계)
                                    let (sec_str, sec_color, sec_tip) = if let Some(net2) = row.profit_secondary {
                                        let c_str = format_signed_number(net2);
                                        let color = if net2 >= 70 {
                                            Color32::from_rgb(255, 215, 0)
                                        } else if net2 > 0 {
                                            Color32::from_rgb(100, 235, 120)
                                        } else {
                                            Color32::from_rgb(255, 90, 90)
                                        };
                                        let sec_name = row.secondary_ing_name.unwrap_or("-");
                                        let tip = format!("• 2차 하위재료: [{}] 자체 가공 단계 거침\n• 환산 투입원가: {} 데카\n• 2회 연속 가공 순마진: {} 데카",
                                            sec_name, format_number(row.secondary_cost.unwrap_or(0)), format_signed_number(net2));
                                        (c_str, color, tip)
                                    } else {
                                        ("- (단일 단계)".to_string(), Color32::GRAY, "2차 가공 단계 없음 (단일 단계 가공품)".to_string())
                                    };
                                    ui.label(RichText::new(sec_str).strong().color(sec_color))
                                        .on_hover_text(sec_tip);

                                    // 7. 목표 N개 자체 순익
                                    let best_profit = row.profit_secondary.or(row.profit_primary);
                                    if let Some(p) = best_profit {
                                        let total_batch_net = (p as f64 * (batch_count as f64 / row.produced_per_craft.max(1) as f64)).round() as i64;
                                        let b_color = if total_batch_net > 0 { Color32::WHITE } else { Color32::LIGHT_RED };
                                        ui.label(RichText::new(format!("{} 데카", format_number(total_batch_net))).color(b_color));
                                    } else {
                                        ui.label("-");
                                    }

                                    // 8. 추천 제작 전략 뱃지
                                    let badge_color = match row.strategy_code {
                                        3 => Color32::from_rgb(255, 215, 0),
                                        2 => Color32::from_rgb(100, 235, 120),
                                        1 => Color32::from_rgb(255, 90, 90),
                                        _ => Color32::GRAY,
                                    };
                                    ui.label(RichText::new(row.strategy_label).color(badge_color).strong());

                                    ui.end_row();
                                }
                            });
                    });

                if let Some(sel) = newly_selected {
                    self.selected_material_name = Some(sel);
                }

                ui.add_space(14.0);

                // 5. 하단 원가 상세 분해 & 스마트 가이드 패널 (선택된 품목)
                if let Some(selected_name) = &self.selected_material_name {
                    if let Some(sel_row) = results.iter().find(|r| &r.name == selected_name) {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(24, 28, 36))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(60, 70, 85)))
                            .rounding(8.0)
                            .inner_margin(14.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("🔍").size(20.0));
                                    ui.label(RichText::new(format!("[{}] 1회 생산 원가 상세 분해 & 스마트 추천 가이드", sel_row.name)).size(15.0).strong().color(Color32::from_rgb(255, 215, 100)));
                                    ui.label(RichText::new(format!("(1회 {}개 산출 | 완제품 판매가: {} 데카 | 실수령: {} 데카)",
                                        sel_row.produced_per_craft,
                                        sel_row.market_price.map_or("-".to_string(), format_number),
                                        sel_row.revenue_net.map_or("-".to_string(), format_number)
                                    )).size(12.0).color(Color32::GRAY));

                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let is_fav = self.is_favorite(&sel_row.name);
                                        let btn_text = if is_fav {
                                            RichText::new("★ 관심 품목 찜 해제").color(Color32::from_rgb(255, 215, 0)).strong()
                                        } else {
                                            RichText::new("⭐ 관심 품목 찜하기").color(Color32::from_rgb(120, 220, 255)).strong()
                                        };
                                        if ui.button(btn_text).on_hover_text("1번째 탭 찜 목록 및 3번째 탭 견적 플래너에 즉시 등록합니다.").clicked() {
                                            item_to_toggle_fav_from_material = Some(sel_row.name.clone());
                                        }
                                    });
                                });

                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(8.0);

                                ui.columns(2, |cols| {
                                    // 좌측: 루트 A (1차 직구매)
                                    cols[0].group(|ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("⚡ [루트 A] 1차 원재료 직구매 제작").strong().color(Color32::from_rgb(120, 220, 255)));
                                            ui.label(RichText::new("(최소 시간/간편 제작)").size(11.0).color(Color32::GRAY));
                                        });
                                        ui.add_space(4.0);

                                        let p_cost = sel_row.primary_cost.map_or("-".to_string(), format_number);
                                        let p_net = sel_row.profit_primary.map_or("-".to_string(), format_signed_number);
                                        let p_hourly = sel_row.hourly_primary.map_or("-".to_string(), format_signed_number);
                                        let color = if sel_row.profit_primary.unwrap_or(0) > 0 { Color32::from_rgb(100, 235, 120) } else { Color32::from_rgb(255, 90, 90) };

                                        ui.label(format!("• 투입 원재료: {} x {}개", sel_row.primary_ing_name, sel_row.primary_ing_qty));
                                        ui.label(format!("• 1차 직구매 총비용: {} 데카", p_cost));
                                        ui.label(RichText::new(format!("• 1회 순마진: {} 데카", p_net)).strong().color(color));
                                        ui.label(RichText::new(format!("• 시간당 시급: {} 데카/h (소요시간: {}초)", p_hourly, sel_row.duration_secs)).color(Color32::LIGHT_GRAY));
                                    });

                                    // 우측: 루트 B (2차 자체 가공)
                                    cols[1].group(|ui| {
                                        ui.set_width(ui.available_width());
                                        let sec_total_dur = sel_row.secondary_duration_secs.unwrap_or(sel_row.duration_secs.saturating_mul(2));
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("🔥 [루트 B] 2차 원재료 자체 가공 제작").strong().color(Color32::from_rgb(255, 120, 120)));
                                            ui.label(RichText::new(format!("(총 {}초 소요)", sec_total_dur)).size(11.0).color(Color32::GRAY));
                                        });
                                        ui.add_space(4.0);

                                        if let Some(sec_name) = sel_row.secondary_ing_name {
                                            let s_cost = sel_row.secondary_cost.map_or("-".to_string(), format_number);
                                            let s_net = sel_row.profit_secondary.map_or("-".to_string(), format_signed_number);
                                            let s_hourly = sel_row.hourly_secondary.map_or("-".to_string(), format_signed_number);
                                            let sec_val = sel_row.profit_secondary.unwrap_or(0);
                                            let s_color = if sec_val >= 70 {
                                                Color32::from_rgb(255, 215, 0)
                                            } else if sec_val > 0 {
                                                Color32::from_rgb(100, 235, 120)
                                            } else {
                                                Color32::from_rgb(255, 90, 90)
                                            };

                                            ui.label(format!("• 2차 하위재료: [{}] 자체 가공 단계 거침", sec_name));
                                            ui.label(format!("• 환산 투입원가: {} 데카", s_cost));
                                            ui.label(RichText::new(format!("• 2회 연속 순마진: {} 데카", s_net)).strong().color(s_color));
                                            ui.label(RichText::new(format!("• 시간당 시급: {} 데카/h (총 소요시간: {}초)", s_hourly, sec_total_dur)).color(Color32::LIGHT_GRAY));
                                        } else {
                                            ui.label("• 2차 하위 가공 단계가 없는 단일 단계 가공품입니다.");
                                            ui.label("• 1차 원재료를 직구매하여 즉시 가공하는 [루트 A]를 이용하십시오.");
                                            ui.label(RichText::new("• 단일 가공만으로도 안정적인 마진 확보 가능").color(Color32::from_rgb(100, 235, 120)));
                                        }
                                    });
                                });

                                ui.add_space(8.0);

                                // 하단 스마트 인사이트 배너
                                egui::Frame::none()
                                    .fill(Color32::from_rgb(16, 20, 26))
                                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(45, 55, 70)))
                                    .rounding(6.0)
                                    .inner_margin(10.0)
                                    .show(ui, |ui| {
                                        if sel_row.is_primary_loss {
                                            if let Some(p2) = sel_row.profit_secondary {
                                                if p2 > 0 {
                                                    let saved = p2 - sel_row.profit_primary.unwrap_or(0);
                                                    ui.label(RichText::new(format!("⚠️ [직구매 적자 경고]: [{}]은 1차 재료를 거래소에서 바로 사서 제작하면 10% 판매 수수료 때문에 1회당 {} 데카의 손해가 발생합니다! 반드시 2차 재료 [{}]부터 자체 가공하십시오. (1회당 +{} 데카 흑자 반전)",
                                                        sel_row.name,
                                                        sel_row.profit_primary.map_or(0, |n| -n),
                                                        sel_row.secondary_ing_name.unwrap_or("하위재료"),
                                                        format_number(saved)
                                                    )).color(Color32::from_rgb(255, 100, 100)).strong());
                                                } else {
                                                    ui.label(RichText::new(format!("⚠️ [전 구간 적자 경고]: [{}]은 현재 시세 기준 1차 직구매({} 데카)와 2차 자체 가공({} 데카) 모두 판매 수수료 10% 차감 후 손해가 발생합니다. 시세 회복 시 제작을 권장합니다.",
                                                        sel_row.name,
                                                        sel_row.profit_primary.map_or_else(|| "-".to_string(), format_signed_number),
                                                        format_signed_number(p2)
                                                    )).color(Color32::from_rgb(255, 100, 100)).strong());
                                                }
                                            } else {
                                                ui.label(RichText::new(format!("⚠️ [직구매 적자 경고]: [{}]은 현재 시세 기준 1차 재료를 매입해 제작하면 판매 수수료 10% 차감 후 1회당 {} 데카 손해가 발생합니다.",
                                                    sel_row.name,
                                                    sel_row.profit_primary.map_or(0, |n| -n)
                                                )).color(Color32::from_rgb(255, 100, 100)).strong());
                                            }
                                        } else if let (Some(p1), Some(p2)) = (sel_row.profit_primary, sel_row.profit_secondary) {
                                            let saved = p2 - p1;
                                            ui.label(RichText::new(format!("💡 [노력 대비 추천]: 2차 재료 [{}]부터 직접 가공하면 1회당 {} 데카가 더 절약되어 순이익이 크게 증가합니다! 시간 여유가 있을 때는 자체 가공을, 빠른 회전이 필요할 때는 직구매를 추천합니다.",
                                                sel_row.secondary_ing_name.unwrap_or("하위재료"),
                                                format_number(saved)
                                            )).color(Color32::from_rgb(120, 230, 140)).strong());
                                        } else {
                                            ui.label(RichText::new("💡 [간편 제작 추천]: 1차 재료를 거래소에서 바로 매입하여 가공해도 안정적인 수익이 보장되는 품목입니다.").color(Color32::from_rgb(100, 215, 255)).strong());
                                        }
                                    });
                            });
                    }
                }

                if let Some(name) = item_to_toggle_fav_from_material {
                    if self.toggle_favorite(&name) {
                        if !self.has_monitored_item(&name) {
                            self.add_item_to_monitored(&name);
                        }
                        self.selected_item = name;
                    }
                }

                ui.add_space(16.0);
            });
    }
}

/// 시세 목록 반응형 4열 컬럼 X좌표 계산: (현재가, 기간최저, 기간최고, 삭제버튼 좌측)
fn compute_market_columns(base_x: f32, available_w: f32) -> (f32, f32, f32, f32) {
    let w = available_w.max(460.0);
    let del_left = base_x + w - 28.0;
    let col_max = del_left - 8.0;
    let col_min = col_max - 92.0;
    let col_cur = col_min - 92.0;
    (col_cur, col_min, col_max, del_left)
}

/// 시간순 정렬된 스냅샷에서 cutoff 이후 구간만 반환. 시각 형식이 고정폭이라 문자열 비교로 충분하다
fn snapshots_since<'a>(snaps: &'a [SnapshotRecord], cutoff: &str) -> &'a [SnapshotRecord] {
    &snaps[snaps.partition_point(|s| s.scraped_at.as_str() < cutoff)..]
}

/// 키워드 배열 중 하나 이상을 포함하는 품목을 시드/모니터링/로컬 시세에서 ZZ 중복 제거해 수집
fn collect_keyword_items(
    keywords: &[&str],
    seed_items: &[&str],
    monitored_items: &[String],
    latest_prices: &HashMap<String, i64>,
) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let matches = |s: &str| keywords.iter().any(|kw| s.contains(kw));

    for &s in seed_items {
        if matches(s) && seen.insert(strip_zz_suffix(s).to_string()) {
            out.push(s.to_string());
        }
    }
    for s in monitored_items {
        if matches(s) && seen.insert(strip_zz_suffix(s).to_string()) {
            out.push(s.clone());
        }
    }
    for s in latest_prices.keys() {
        let base = strip_zz_suffix(s);
        if matches(base) && seen.insert(base.to_string()) {
            out.push(base.to_string());
        }
    }
    out
}

/// 장비 시리즈 키워드(잔영/서리/해연/혹한) 기준 품목 수집 (직업 필터 호환, ZZ 중복 제거)
fn collect_series_items(
    series: &str,
    job_name: &str,
    all_recipes: &[RecipeRecord],
    monitored_items: &[String],
    latest_prices: &HashMap<String, i64>,
) -> Vec<String> {
    let job_ok = |name: &str| job_name == "미연동" || is_job_equipment(job_name, name);
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();

    for r in all_recipes {
        if r.display_name.contains(series)
            && job_ok(&r.display_name)
            && seen.insert(strip_zz_suffix(&r.display_name).to_string())
        {
            out.push(r.display_name.clone());
        }
    }
    for s in monitored_items {
        if s.contains(series)
            && job_ok(s)
            && seen.insert(strip_zz_suffix(s).to_string())
        {
            out.push(s.clone());
        }
    }
    for s in latest_prices.keys() {
        let base = strip_zz_suffix(s);
        if base.contains(series)
            && job_ok(base)
            && seen.insert(base.to_string())
        {
            out.push(base.to_string());
        }
    }
    out
}

/// 품목 목록을 최신 시세 높은 순으로 정렬 (시세 없음은 맨 뒤, 동률 시 이름 오름차순)
fn sort_items_by_price_desc(items: &mut [String], latest_prices: &HashMap<String, i64>) {
    items.sort_by(|a, b| {
        let pa = crate::config::lookup_price(latest_prices, a);
        let pb = crate::config::lookup_price(latest_prices, b);
        match (pb, pa) {
            (Some(b_p), Some(a_p)) => b_p.cmp(&a_p).then_with(|| a.cmp(b)),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => a.cmp(b),
        }
    });
}

/// 로컬 시세 맵에서 ZZ 중복을 제거하고 가격 높은 순 상위 N개 품목명을 반환 (추가 CLI 호출 없음)
fn top_expensive_items(latest_prices: &HashMap<String, i64>, limit: usize) -> Vec<String> {
    let mut best_by_base: HashMap<String, i64> = HashMap::new();
    for (name, &price) in latest_prices {
        if price <= 0 {
            continue;
        }
        let base = strip_zz_suffix(name).to_string();
        best_by_base
            .entry(base)
            .and_modify(|p| {
                if price > *p {
                    *p = price;
                }
            })
            .or_insert(price);
    }

    let mut ranked: Vec<(String, i64)> = best_by_base.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.into_iter().take(limit).map(|(name, _)| name).collect()
}

/// 초 단위 잔여 시간을 읽기 쉬운 한글 포맷(초 / 분 초 / 시간 분)으로 변환
fn format_duration_short(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        format!("{}시간 {}분", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}분 {:02}초", s / 60, s % 60)
    } else {
        format!("{}초", s)
    }
}

/// 확률 수치 표시 헬퍼 (정수면 정수, 소수점이 있으면 소수 1자리 표시)
fn format_rate(rate: f64) -> String {
    if (rate - rate.round()).abs() < 1e-6 {
        format!("{:.0}", rate.round())
    } else {
        format!("{:.1}", rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_requested_while_running_is_replayed_once() {
        let mut gate = RefreshGate::default();
        assert!(gate.begin(false));
        assert!(!gate.begin(true), "동시 실행 금지");
        assert!(!gate.begin(false));
        assert_eq!(gate.finish(), Some(true), "재시도 팝업 플래그 유지");
        assert!(gate.begin(true));
        assert_eq!(gate.finish(), None);
    }

    #[test]
    fn snapshots_since_keeps_rows_at_or_after_cutoff() {
        let snap = |id, at: &str| SnapshotRecord {
            id,
            item_name: "x".into(),
            rarity: None,
            star: None,
            season: None,
            min_unit_price: 1,
            in_stock: true,
            scraped_at: at.into(),
        };
        let snaps = vec![
            snap(1, "2026-12-01 09:59:59"),
            snap(2, "2026-12-01 10:00:00"),
            snap(3, "2026-12-02 00:00:00"),
        ];
        let ids: Vec<i64> = snapshots_since(&snaps, "2026-12-01 10:00:00").iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![2, 3]);
        assert!(snapshots_since(&snaps, "2027-01-01 00:00:00").is_empty());
    }

    #[test]
    fn strip_zz_and_alt_zz_handle_multiple_suffixes() {
        assert_eq!(strip_zz_suffix("검ZZ"), "검");
        assert_eq!(strip_zz_suffix("검ZZZZ"), "검");
        assert_eq!(strip_zz_suffix("검"), "검");
        assert_eq!(alt_zz_name("검ZZZZ"), "검");
        assert_eq!(alt_zz_name("검"), "검ZZ");
    }

    #[test]
    fn format_duration_short_formats_readable_units() {
        assert_eq!(format_duration_short(45), "45초");
        assert_eq!(format_duration_short(125), "2분 05초");
        assert_eq!(format_duration_short(3720), "1시간 2분");
    }

    #[test]
    fn refresh_task_guard_sends_aborted_when_dropped_incomplete() {
        let (tx, rx) = mpsc::channel();
        {
            let _guard = RefreshTaskGuard {
                tx,
                ctx: egui::Context::default(),
                from_retry_popup: true,
                completed: false,
            };
        }
        match rx.try_recv().expect("RefreshAborted 이벤트 수신 필수") {
            AppAsyncEvent::RefreshAborted { from_retry_popup } => {
                assert!(from_retry_popup);
            }
            _ => panic!("RefreshCompleted가 아닌 RefreshAborted여야 합니다"),
        }
    }

    #[test]
    fn top_expensive_items_dedups_zz_filters_non_positive_and_limits_to_20() {
        let mut prices = HashMap::new();
        for i in 1..=25 {
            prices.insert(format!("아이템{:02}", i), i * 100);
        }
        // ZZ 중복 및 비양수 가격 섞기
        prices.insert("아이템25ZZ".to_string(), 2500);
        prices.insert("아이템24ZZ".to_string(), 9999);
        prices.insert("공짜아이템".to_string(), 0);
        prices.insert("오류아이템".to_string(), -50);

        let top = top_expensive_items(&prices, 20);
        assert_eq!(top.len(), 20);
        assert_eq!(top[0], "아이템24"); // 9999 (ZZ 병합 후 최고가)
        assert_eq!(top[1], "아이템25"); // 2500 (중복 없이 1개)
        assert_eq!(top[19], "아이템06"); // 600
        assert!(!top.iter().any(|n| n == "공짜아이템" || n == "오류아이템"));
    }

    #[test]
    fn season3_stones_are_registered_in_groups_and_default_monitored() {
        assert_eq!(GROUP_MAGIC_STONES.len(), 6);
        assert_eq!(GROUP_SOUL_STONES.len(), 10);
        for s in GROUP_MAGIC_STONES.iter().chain(GROUP_SOUL_STONES.iter()) {
            assert!(
                crate::config::DEFAULT_MONITORED_NAMES.contains(s),
                "기본 모니터링 목록 누락: {}",
                s
            );
            assert!(
                crate::config::GROUP_MATERIALS.contains(s),
                "재료 그룹 누락: {}",
                s
            );
        }
    }

    #[test]
    fn boxes_collections_and_series_groups_filter_and_sort_by_price_desc() {
        let mut prices = HashMap::new();
        prices.insert("테스트 패키지".to_string(), 5000);
        prices.insert("바람개비 모자 상자(거래가능)".to_string(), 12000);
        prices.insert("특별 선택 상자".to_string(), 9000);
        prices.insert("서머 바캉스 컬렉션 백".to_string(), 35000);
        prices.insert("신규 컬렉션 상자".to_string(), 40000);
        prices.insert("서리의 대검ZZ".to_string(), 20000);
        prices.insert("혹한의 갑옷 상의ZZ".to_string(), 50000);
        prices.insert("일반 물약".to_string(), 100);

        let mut boxes = collect_keyword_items(
            &["패키지", "선택 상자", "모자 상자"],
            GROUP_BOXES,
            &[],
            &prices,
        );
        sort_items_by_price_desc(&mut boxes, &prices);
        assert_eq!(boxes[0], "바람개비 모자 상자(거래가능)");
        assert_eq!(boxes[1], "특별 선택 상자");
        assert_eq!(boxes[2], "테스트 패키지");
        assert!(!boxes.iter().any(|n| n == "일반 물약"));

        let mut cols = collect_keyword_items(&["컬렉션"], GROUP_BAGS, &[], &prices);
        sort_items_by_price_desc(&mut cols, &prices);
        assert_eq!(cols[0], "신규 컬렉션 상자");
        assert_eq!(cols[1], "서머 바캉스 컬렉션 백");

        let mut frost = collect_series_items("서리", "미연동", &[], &[], &prices);
        sort_items_by_price_desc(&mut frost, &prices);
        assert_eq!(frost, vec!["서리의 대검".to_string()]);

        let mut severe = collect_series_items("혹한", "미연동", &[], &[], &prices);
        sort_items_by_price_desc(&mut severe, &prices);
        assert_eq!(severe, vec!["혹한의 갑옷 상의".to_string()]);

        assert_eq!(ItemGroup::Bags.label(), "컬렉션");
        assert_eq!(ItemGroup::Remnant.label(), "잔영");
        assert_eq!(ItemGroup::Frost.label(), "서리");
        assert_eq!(ItemGroup::Abyss.label(), "해연");
        assert_eq!(ItemGroup::SevereCold.label(), "혹한");
    }

    #[test]
    fn seed_boxes_and_collections_are_all_in_default_monitored() {
        assert_eq!(GROUP_BOXES.len(), 16);
        assert_eq!(GROUP_BAGS.len(), 13);
        for item in GROUP_BOXES.iter().chain(GROUP_BAGS.iter()) {
            assert!(
                crate::config::DEFAULT_MONITORED_NAMES.contains(item),
                "기본 모니터링 목록 누락: {}",
                item
            );
        }
    }
}
