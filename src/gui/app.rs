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
use super::theme;
use eframe::egui::{self, Color32, RichText, Stroke};
use egui_plot::{Line, Plot, PlotPoints};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

/// 창이 넓어도 표 안이 비지 않도록 플래너·데카벌이 탭 내용이 차지하는 최대 폭
const CONTENT_MAX_WIDTH: f32 = 1260.0;

const DAY_SECS: f64 = 86_400.0;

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

/// 시세 탭 위의 지수와 급등·급락 순위. 시세나 기간이 바뀔 때만 다시 계산한다
struct MarketBoard {
    period_days: u32,
    /// 기간 시작을 100으로 본 전체 품목 지수
    total: Option<f64>,
    groups: Vec<(ItemGroup, &'static str, f64)>,
    /// 많이 오른 순 (품목명, 등락률 %)
    gainers: Vec<(String, f64)>,
    /// 많이 내린 순
    losers: Vec<(String, f64)>,
}

/// 진행 중인 매물수량 일괄 조회
struct QuantityScan {
    done: usize,
    total: usize,
    cancel: Arc<AtomicBool>,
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
    quantities: Option<HashMap<String, Vec<(String, i64)>>>,
    delisted: Option<HashSet<String>>,
    user_added: Option<HashSet<String>>,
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
    QuantityMeasured {
        item_name: String,
        recorded_at: String,
        quantity: i64,
    },
    QuantityScanProgress {
        done: usize,
    },
    QuantityScanFinished {
        message: String,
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
        quantities_added: usize,
        /// 받은 뒤 올리기에 대한 안내
        note: String,
        /// 서버에 올릴 자료와 읽은 파일의 sha. 사용자가 확인하면 올린다
        upload: Option<(crate::store::repository::SharedUpload, String)>,
        error: Option<String>,
    },
    SharedSyncProgress(String),
    SharedUploaded(Result<(), String>),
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
            ItemGroup::Favorites => "찜 목록",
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

/// 제작 계산기의 분류 버튼 (시세 탭과 같은 순서)
const CRAFT_GRADES: [&str; 5] = ["전체", "잔영", "서리", "해연", "혹한"];

pub struct MobiMarketApp {
    cli: Arc<CliClient>,
    db: Database,
    collector: Collector,

    // 네비게이션 상태
    active_tab: MainTab,

    // 자동 수집 주기 슬라이더 (분 단위)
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
    craft_grade_filter: String, // CRAFT_GRADES 중 하나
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
    market_board: Option<MarketBoard>,
    /// 전광판 두 줄(그룹 지수, 급등·급락)이 왼쪽으로 흘러간 거리
    ticker_offsets: [f32; 2],

    // [v1.3.0 신규 CLI 연동 상태]
    craft_status_cache: HashMap<String, (bool, Option<String>)>,
    altering_works: Option<AlteringWorksResponse>,
    deca_balance: Option<i64>,
    spirit_wing_balance: Option<i64>,
    /// 품목별 매물수량 기록 (ZZ를 뗀 이름 → 시간순 (시각, 수량))
    quantities: HashMap<String, Vec<(String, i64)>>,
    /// 거래소에서 사라져 목록·지수에서 숨기는 품목 (ZZ를 뗀 이름)
    delisted: HashSet<String>,
    user_added: HashSet<String>,
    /// 정렬용 수량. 누른 행이 바로 튀어 오르지 않도록 새로고침·일괄 조회가 끝날 때만 갱신한다
    quantity_order: HashMap<String, i64>,
    quantity_scan: Option<QuantityScan>,
    quantity_scan_confirm: bool,
    quantity_scan_msg: Option<String>,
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
    shared_sync_open: bool,
    /// 저장소 주인의 PC에서만 켜진다. 일반 사용자에게는 서버에 올리기와 매물수량 일괄 조회를 보이지 않는다
    is_owner_pc: std::sync::Arc<std::sync::atomic::AtomicBool>,
    shared_upload: Option<(crate::store::repository::SharedUpload, String)>,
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
        theme::setup(&cc.egui_ctx);

        let (tx, rx) = mpsc::channel();
        let initial_epoch = collector.collection_epoch.load(Ordering::Acquire);

        let mut app = Self {
            cli,
            db,
            collector,
            active_tab: MainTab::MarketPrices,
            interval_minutes: (crate::config::DEFAULT_COLLECT_INTERVAL_SECS / 60) as u32,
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
            market_board: None,
            ticker_offsets: [0.0; 2],
            craft_status_cache: HashMap::new(),
            altering_works: None,
            deca_balance: None,
            spirit_wing_balance: None,
            quantities: HashMap::new(),
            delisted: HashSet::new(),
            user_added: HashSet::new(),
            quantity_order: HashMap::new(),
            quantity_scan: None,
            quantity_scan_confirm: false,
            quantity_scan_msg: None,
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
            shared_sync_open: false,
            is_owner_pc: {
                let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let result = flag.clone();
                tokio::spawn(async move {
                    result.store(crate::store::shared_sync::is_owner_pc().await, Ordering::Relaxed);
                });
                flag
            },
            shared_upload: None,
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
                    if payload.cli_connected && !self.cli_connected {
                        self.price_detail_error = None; // 미연동 때의 오류가 남아 호가 자동 조회를 막지 않게 한다
                    }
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
                            && !self.is_favorite(&self.selected_item)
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

                    if let Some(delisted) = payload.delisted {
                        self.delisted = delisted;
                    }
                    if let Some(user_added) = payload.user_added {
                        self.user_added = user_added;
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
                        self.market_board = None;
                        self.material_profit_dirty = true;
                    }

                    if let Some(quantities) = payload.quantities {
                        self.quantities = quantities;
                        self.update_quantity_order();
                    }

                    if let Some(favs) = payload.favorites {
                        if payload.favorites_seq == self.favorites_seq {
                            self.favorites = favs;
                        }
                    }

                    if let Some(status_map) = payload.craft_status_cache {
                        self.craft_status_cache = status_map;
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
                AppAsyncEvent::QuantityMeasured { item_name, recorded_at, quantity } => {
                    self.quantities
                        .entry(strip_zz_suffix(&item_name).to_string())
                        .or_default()
                        .push((recorded_at, quantity));
                }
                AppAsyncEvent::QuantityScanProgress { done } => {
                    if let Some(scan) = &mut self.quantity_scan {
                        scan.done = done;
                    }
                }
                AppAsyncEvent::QuantityScanFinished { message } => {
                    self.quantity_scan = None;
                    self.quantity_scan_msg = Some(message);
                    self.update_quantity_order();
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
                    quantities_added,
                    note,
                    upload,
                    error,
                } => {
                    self.is_syncing_shared = false;
                    if let Some(e) = error {
                        self.shared_sync_msg = Some(format!("서버 자료를 받지 못했습니다: {}", e));
                    } else if recipes_added == 0 && snapshots_added == 0 && quantities_added == 0 {
                        self.shared_sync_msg = Some(format!("서버에서 새로 받을 자료가 없습니다.\n{note}"));
                    } else {
                        self.shared_sync_msg = Some(format!(
                            "서버에서 받음: 시세 {}건, 매물수량 {}건, 레시피 {}건\n{note}",
                            snapshots_added, quantities_added, recipes_added
                        ));
                        self.trigger_refresh(false);
                    }
                    self.shared_upload = upload;
                }
                AppAsyncEvent::SharedSyncProgress(message) => self.shared_sync_msg = Some(message),
                AppAsyncEvent::SharedUploaded(result) => {
                    self.is_syncing_shared = false;
                    self.shared_sync_msg = Some(match result {
                        Ok(()) => "서버에 올렸습니다. 다른 사용자에게는 몇 분 뒤 반영됩니다.".to_string(),
                        Err(e) => format!("서버에 올리지 못했습니다. 이 PC의 자료는 그대로입니다.\n{e}"),
                    });
                }
            }
        }
    }

    /// 서버 자료를 받아 로컬 DB에 합치고, 이 PC에 쓰기 권한이 있으면 올릴 자료를 준비한다 (올리기는 사용자가 확인한 뒤)
    fn trigger_shared_market_sync(&mut self) {
        if self.is_syncing_shared {
            return;
        }
        self.is_syncing_shared = true;
        self.shared_sync_open = true;
        self.shared_upload = None;
        self.shared_sync_msg = Some("서버 자료를 받는 중...".to_string());
        let db = self.db.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        let collector = self.cli_connected.then(|| self.collector.clone());
        let is_owner = self.is_owner_pc.load(Ordering::Relaxed);

        tokio::spawn(async move {
            let result = sync_with_server(&db, is_owner, collector, |message| {
                let _ = tx.send(AppAsyncEvent::SharedSyncProgress(message.to_string()));
                ctx.request_repaint();
            })
            .await;
            let _ = tx.send(result.unwrap_or_else(|e| AppAsyncEvent::SharedMarketSynced {
                recipes_added: 0,
                snapshots_added: 0,
                quantities_added: 0,
                note: String::new(),
                upload: None,
                error: Some(e),
            }));
            ctx.request_repaint();
        });
    }

    /// 동기화 진행 상황, 올리기 확인, 결과를 보여주는 창
    fn render_shared_sync_window(&mut self, ctx: &egui::Context) {
        if !self.shared_sync_open {
            return;
        }
        egui::Window::new(if self.is_owner_pc.load(Ordering::Relaxed) { "서버와 동기화" } else { "서버 시세 받기" })
            .id(egui::Id::new("shared_sync_window"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_width(400.0);
                if let Some(message) = &self.shared_sync_msg {
                    ui.label(RichText::new(message.trim_end()).size(13.0).color(theme::INK));
                }
                if let Some((upload, _)) = &self.shared_upload {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "이 PC의 시세 {}건과 매물수량 {}건을 서버에 올릴까요?",
                            format_number(upload.snapshots as i64),
                            format_number(upload.quantities as i64)
                        ))
                        .font(theme::semibold(14.0))
                        .color(theme::AMBER),
                    );
                    ui.label(
                        RichText::new("누구나 볼 수 있는 자료입니다. 찜과 직접 추가한 품목은 올리지 않습니다.")
                            .size(12.0)
                            .color(theme::MUTE),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if self.shared_upload.is_some()
                        && ui.add(theme::primary_button(ctx, "basket", "서버에 올리기")).clicked()
                    {
                        self.upload_shared_market();
                    }
                    let close = if self.shared_upload.is_some() { "올리지 않기" } else { "닫기" };
                    if ui.button(close).clicked() {
                        self.shared_upload = None;
                        self.shared_sync_open = false;
                    }
                });
            });
    }

    fn upload_shared_market(&mut self) {
        let Some((upload, sha)) = self.shared_upload.take() else { return };
        self.is_syncing_shared = true;
        self.shared_sync_msg = Some("서버에 올리는 중...".to_string());
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        tokio::spawn(async move {
            let result = crate::store::shared_sync::upload_server_file(&upload.json, &sha).await;
            let _ = tx.send(AppAsyncEvent::SharedUploaded(result));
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

            let monitored_items = db.get_monitored_items().await.ok();
            let recipes = db.get_recipes(None).await.ok();
            let snapshots_grouped = db.get_all_snapshots_grouped(5000).await.ok();
            let favorites = db.get_all_favorites().await.ok();
            let quantities = db.get_quantities().await.ok();
            let delisted = db.get_delisted().await.ok();
            let user_added = db.get_user_added_items().await.ok();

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
                quantities,
                delisted,
                user_added,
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
            if last.elapsed() < crate::cli::client::PRICE_DETAIL_MIN_INTERVAL {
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
        let db = self.db.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        let (entry, star) = self.market_entry(&name);

        tokio::spawn(async move {
            let result = cli.get_market_price_detail(&entry, None, star, None).await;
            if let Ok(detail) = &result {
                record_quantity(&db, &tx, &name, detail).await;
            }
            let _ = tx.send(AppAsyncEvent::PriceDetailCompleted {
                seq,
                item_name: name,
                result,
            });
            ctx.request_repaint();
        });
    }

    /// 매물수량 일괄 조회. 게임이 끊길 수 있어 사용자가 경고를 확인하고 누를 때만 부른다
    fn start_quantity_scan(&mut self, names: Vec<String>) {
        if self.quantity_scan.is_some() || names.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let total = names.len();
        let entries: Vec<(String, Option<i64>)> = names.iter().map(|n| self.market_entry(n)).collect();
        self.quantity_scan = Some(QuantityScan { done: 0, total, cancel: cancel.clone() });
        self.quantity_scan_msg = None;

        let cli = self.cli.clone();
        let db = self.db.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        tokio::spawn(async move {
            let (mut ok, mut skipped) = (0, 0);
            let mut stopped = None;
            for (i, (name, star)) in entries.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    stopped = Some("중지했습니다".to_string());
                    break;
                }
                match cli.get_market_price_detail(name, None, *star, None).await {
                    Ok(detail) => {
                        record_quantity(&db, &tx, name, &detail).await;
                        ok += 1;
                    }
                    // 이 품목만의 문제면 넘어가고, 연결이 끊긴 것이면 더 부르지 않는다
                    Err(e) if ["ambiguous_item", "not_found", "rate_limited"].iter().any(|k| e.contains(k)) => {
                        skipped += 1;
                    }
                    Err(e) => {
                        tracing::warn!("매물수량 조회 중단: {}", e);
                        stopped = Some("게임 응답이 없어 멈췄습니다".to_string());
                        break;
                    }
                }
                let _ = tx.send(AppAsyncEvent::QuantityScanProgress { done: i + 1 });
                ctx.request_repaint();
            }
            let mut message = format!("매물수량 {ok}개 조회");
            if skipped > 0 {
                message += &format!(", {skipped}개는 확인 불가");
            }
            if let Some(reason) = stopped {
                message += &format!(" · {reason}");
            }
            let _ = tx.send(AppAsyncEvent::QuantityScanFinished { message });
            ctx.request_repaint();
        });
    }

    /// 호가를 부를 때 쓸 거래소 등록 이름과 별 등급. 목록은 ZZ를 뗀 이름이라 수집된 원래 이름을 찾아 쓴다
    fn market_entry(&self, item_name: &str) -> (String, Option<i64>) {
        let name = self
            .snapshots_cache
            .get(strip_zz_suffix(item_name))
            .and_then(|snaps| snaps.last())
            .map_or(item_name, |s| &s.item_name);
        // ZZ 장비는 각인 등급마다 품목이 따로 있어, 목록의 최저가와 같은 각인 안 된 장비(0)를 고른다
        (name.to_string(), name.ends_with("ZZ").then_some(0))
    }

    fn update_quantity_order(&mut self) {
        self.quantity_order = self
            .quantities
            .keys()
            .filter_map(|name| Some((name.clone(), self.latest_quantity(name)?)))
            .collect();
    }

    /// 마지막으로 확인한 매물수량. 대략적인 규모를 보는 용도라 오래된 값도 보여준다
    fn latest_quantity(&self, item_name: &str) -> Option<i64> {
        self.quantities.get(strip_zz_suffix(item_name))?.last().map(|(_, quantity)| *quantity)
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
        let mut items = self.all_group_items(group);
        // 찜과 직접 추가한 품목은 사용자가 고른 것이므로 사라졌어도 남긴다 (남아야 직접 뺄 수 있다)
        if group != ItemGroup::Favorites {
            items.retain(|name| !self.delisted.contains(strip_zz_suffix(name)) || self.user_added.contains(name));
        }
        items
    }

    fn all_group_items(&self, group: ItemGroup) -> Vec<String> {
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
        egui::TopBottomPanel::top("top_header")
            .show_separator_line(false)
            .frame(egui::Frame::none().fill(theme::PANEL).inner_margin(egui::Margin {
                left: 12.0,
                right: 12.0,
                top: 8.0,
                bottom: 0.0,
            }))
            .show(ctx, |ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                // 로고 옆에 컨트롤을 놓을 자리가 모자라면 다음 줄로 내린다
                const CONTROLS_WIDTH: f32 = 715.0;
                let mut controls_shown = false;
                ui.horizontal(|ui| {
                    ui.add(theme::game_icon(ctx, 44.0));
                    ui.label(RichText::new("MobiMarket").font(theme::semibold(25.0)).color(theme::INK));
                    ui.label(
                        RichText::new(format!(" {} ", APP_VERSION))
                            .size(12.0)
                            .color(theme::GOLD)
                            .background_color(theme::HOVER),
                    );

                    if self.cli_connected {
                        theme::icon_label(
                            ui,
                            "ok",
                            RichText::new(format!("CLI 연동됨 ({}, {})", self.character_info, self.job_name))
                                .color(theme::MINT),
                        );
                    } else {
                        theme::icon_label(
                            ui,
                            "off",
                            RichText::new("게임 미실행 / CLI 미연동").color(theme::CORAL),
                        );
                        if ui.add(theme::icon_button(ctx, "bulb", "AI 커넥터 켜기 안내")).clicked() {
                            self.show_ai_connector_popup = true;
                        }
                    }

                    if ui.available_width() >= CONTROLS_WIDTH {
                        controls_shown = true;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.header_controls(ui);
                        });
                    }
                });
                if !controls_shown {
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 32.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| self.header_controls(ui),
                    );
                }

                ui.add_space(4.0);

                // 메인 탭바
                let mat_tab_label = match self.altering_works.as_ref().map(|w| w.completed_count) {
                    Some(cnt) if cnt > 0 => format!("제작재료 데카벌이 (완료 {}건)", cnt),
                    _ => "제작재료 데카벌이".to_string(),
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
                    ui.spacing_mut().button_padding = egui::vec2(14.0, 7.0);
                    for (tab, icon, label) in [
                        (MainTab::MarketPrices, "tag", "주요 아이템 시세"),
                        (MainTab::CraftCalculator, "hammer", "제작 아이템 계산기"),
                        (MainTab::TimingAnalysis, "star", "내 찜 & 스펙업 견적"),
                        (MainTab::MaterialProfit, "coin", mat_tab_label.as_str()),
                    ] {
                        let active = self.active_tab == tab;
                        let (fill, color) = if active {
                            (theme::BG, theme::AMBER)
                        } else {
                            (theme::PANEL, theme::MUTE)
                        };
                        let button = theme::icon_button(ctx, icon, RichText::new(label).size(15.0).color(color))
                            .fill(fill)
                            .stroke(Stroke::NONE)
                            .rounding(egui::Rounding { nw: 10.0, ne: 10.0, sw: 0.0, se: 0.0 });
                        if ui.add(button).clicked() {
                            self.active_tab = tab;
                        }
                    }
                });
            });

        // 메인 콘텐츠 패널
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG).inner_margin(egui::Margin::symmetric(12.0, 10.0)))
            .show(ctx, |ui| match self.active_tab {
                MainTab::MarketPrices => self.view_market_prices(ui),
                MainTab::CraftCalculator => self.view_craft_calculator(ui),
                MainTab::TimingAnalysis => self.view_timing_analysis(ui),
                MainTab::MaterialProfit => self.view_material_profit_calculator(ui),
            });

        // AI 커넥터 비활성화 안내 팝업 모달
        self.render_ai_connector_popup(ctx);
        self.render_shared_sync_window(ctx);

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

                theme::heading(ui, "warn", "[AI 커넥터] 설정이 꺼져 있습니다!", 18.0);

                ui.add_space(8.0);
                ui.label(
                    RichText::new("게임 내에서 '마비노기 모바일 AI 커넥터'가 활성화되어 있어야 거래소 실시간 시세 및 내 가방/창고 아이템을 조회할 수 있습니다.")
                        .size(13.0)
                        .color(theme::INK),
                );

                ui.add_space(10.0);

                egui::Frame::none()
                    .fill(theme::FIELD)
                    .stroke(Stroke::new(1.0_f32, theme::LINE))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .rounding(10.0)
                    .show(ui, |ui| {
                        theme::icon_label(ui, "bulb", RichText::new("게임 내 활성화 방법").font(theme::semibold(13.0)).color(theme::AMBER));
                        ui.add_space(4.0);
                        ui.label("1. 게임 화면 우측 상단 메뉴 또는 ESC 키 -> [환경설정] -> [게임]");
                        ui.label("2. [AI 제어] 항목 찾기");
                        ui.label("3. [마비노기 모바일 AI 커넥터] 스위치를 켬(ON)으로 설정");
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("※ 일주일간 미사용 시 게임에서 자동으로 비활성화되므로 다시 켜주셔야 합니다.")
                                .size(11.0)
                                .color(theme::MUTE),
                        );
                    });

                if self.ai_connector_retry_failed {
                    ui.add_space(8.0);
                    theme::icon_label(
                        ui,
                        "off",
                        RichText::new("아직 연결되지 않았습니다. 게임 내에서 커넥터를 ON으로 켠 후 다시 시도해 주세요.")
                            .color(theme::CORAL)
                            .size(12.0),
                    );
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if self.is_retrying_connector {
                        ui.add_enabled(
                            false,
                            theme::primary_button(ctx, "refresh", "연결 확인 중..."),
                        );
                    } else if ui.add(theme::primary_button(ctx, "refresh", "다시 연결 시도")).clicked() {
                        self.ai_connector_retry_failed = false;
                        self.is_retrying_connector = true;
                        self.trigger_refresh(true);
                    }

                    if ui.button("닫기").clicked() {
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
    /// 헤더 우측 컨트롤 (오른쪽부터 배치)
    fn header_controls(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let is_collecting = self.collector.is_collecting.load(Ordering::Relaxed);
        if is_collecting {
            ui.add_enabled(false, theme::primary_button(&ctx, "basket", "최저가 수집 중..."));
        } else if ui.add(theme::primary_button(&ctx, "basket", "최저가 지금 수집")).clicked() {
            if !self.cli_connected {
                // 게임을 나중에 켰을 수 있으니 연결부터 다시 확인한다. 연결되면 안내창은 저절로 닫힌다
                self.show_ai_connector_popup = true;
                self.ai_connector_retry_failed = false;
                self.is_retrying_connector = true;
                self.trigger_refresh(true);
            }
            self.collector.request_immediate_run();
        }

        let (label, tip) = if self.is_owner_pc.load(Ordering::Relaxed) {
            ("서버와 동기화", "서버 자료를 받아 합치고, 서버 기록이 30분 넘게 지났으면 이 PC의 자료를 올립니다.")
        } else {
            ("서버 시세 받기", "서버에 있는 시세와 매물수량을 받아 내 기록에 합칩니다. 내 기록과 찜은 그대로입니다.")
        };
        if ui
            .add_enabled(!self.is_syncing_shared, theme::icon_button(&ctx, "down", label))
            .on_hover_text(self.shared_sync_msg.as_deref().unwrap_or(tip))
            .clicked()
        {
            self.trigger_shared_market_sync();
        }

        let rem_secs = self.collector.remaining_secs.load(Ordering::Relaxed);
        ui.label(
            RichText::new(format!("다음 수집: {:02}분 {:02}초 후", rem_secs / 60, rem_secs % 60))
                .color(theme::MUTE),
        );
        ui.add(theme::icon(&ctx, "sand", 17.0));

        let prev_val = self.interval_minutes;
        egui::ComboBox::from_id_salt("header_interval_combo")
            .selected_text(format!("주기: {}분", self.interval_minutes))
            .width(76.0)
            .show_ui(ui, |ui| {
                for minutes in [1, 5, 10, 30, 60] {
                    ui.selectable_value(&mut self.interval_minutes, minutes, format!("{}분", minutes));
                }
            });
        if prev_val != self.interval_minutes {
            self.collector
                .interval_secs
                .store(self.interval_minutes as u64 * 60, Ordering::Relaxed);
        }
        ui.add(theme::icon(&ctx, "clock", 17.0));

        let period_text = if self.period_days == 0 {
            "기간: 전체".to_string()
        } else {
            format!("기간: {}일", self.period_days)
        };
        egui::ComboBox::from_id_salt("header_period_combo")
            .selected_text(period_text)
            .width(76.0)
            .show_ui(ui, |ui| {
                for days in [1, 3, 7, 14, 30] {
                    ui.selectable_value(&mut self.period_days, days, format!("최근 {}일", days));
                }
                ui.selectable_value(&mut self.period_days, 0, "전체 기간");
            });
        ui.add(theme::icon(&ctx, "cal", 17.0));
    }

    fn build_market_board(&self) -> MarketBoard {
        /// 몇 데카짜리 품목은 1데카만 바뀌어도 순위를 차지하므로 급등·급락에서 뺀다
        const MIN_MOVER_PRICE: i64 = 50;
        const MAX_MOVERS: usize = 5;

        let cutoff = (self.period_days > 0).then(|| {
            let at = chrono::Local::now().naive_local() - chrono::Duration::days(self.period_days as i64);
            at.format("%Y-%m-%d %H:%M:%S").to_string()
        });
        let changes: HashMap<&str, (i64, i64)> = self
            .snapshots_cache
            .iter()
            .filter(|(name, _)| !self.delisted.contains(name.as_str()))
            .filter_map(|(name, snaps)| Some((name.as_str(), price_change(snaps, cutoff.as_deref())?)))
            .collect();

        let groups = [
            (ItemGroup::Materials, "log"),
            (ItemGroup::MagicStones, "magic"),
            (ItemGroup::SoulStones, "soul"),
            (ItemGroup::Boxes, "box"),
            (ItemGroup::Bags, "bag"),
            (ItemGroup::Remnant, "ghost"),
            (ItemGroup::Frost, "snow"),
            (ItemGroup::Abyss, "wave"),
            (ItemGroup::SevereCold, "ice"),
        ]
        .into_iter()
        .filter_map(|(group, icon)| {
            let items = self.get_group_items(group);
            let index = price_index(items.iter().filter_map(|n| changes.get(strip_zz_suffix(n)).copied()))?;
            Some((group, icon, index))
        })
        .collect();

        let mut movers: Vec<(String, f64)> = changes
            .iter()
            .filter(|(_, (from, to))| *from.min(to) >= MIN_MOVER_PRICE && from != to)
            .map(|(name, (from, to))| (name.to_string(), (*to as f64 / *from as f64 - 1.0) * 100.0))
            .collect();
        movers.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        MarketBoard {
            period_days: self.period_days,
            total: price_index(changes.values().copied()),
            groups,
            gainers: movers.iter().filter(|m| m.1 > 0.0).take(MAX_MOVERS).cloned().collect(),
            losers: movers.iter().rev().filter(|m| m.1 < 0.0).take(MAX_MOVERS).cloned().collect(),
        }
    }

    /// 시세 탭 맨 위: 지수 띠와 급등·급락 순위
    fn market_board_strip(&mut self, ui: &mut egui::Ui) {
        if self.market_board.as_ref().is_none_or(|b| b.period_days != self.period_days) {
            self.market_board = Some(self.build_market_board());
        }
        let Some(board) = &self.market_board else { return };
        let base = if board.period_days == 0 {
            "첫 기록".to_string()
        } else {
            format!("{}일 전", board.period_days)
        };
        let mut open_group = None;
        let mut open_item = None;
        let mut offsets = self.ticker_offsets;

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some(total) = board.total else {
                ui.label(
                    RichText::new(format!("{base} 시세가 없어 지수를 계산할 수 없습니다. 기간을 줄여 보세요."))
                        .size(12.0)
                        .color(theme::MUTE),
                );
                return;
            };
            ui.spacing_mut().item_spacing = egui::vec2(14.0, 4.0);
            ui.horizontal(|ui| {
                let title = format!("MOSPI {total:.1}");
                if ticker(ui, "chart", &title, total - 100.0)
                    .on_hover_text(format!(
                        "{base} 시세를 100으로 본 전체 품목의 평균입니다. 비싼 품목과 싼 품목을 똑같이 반영합니다."
                    ))
                    .clicked()
                {
                    open_group = Some(ItemGroup::All);
                }
                let cells: Vec<TickerCell> = board
                    .groups
                    .iter()
                    .map(|(group, icon, index)| TickerCell::new(icon, group.label(), index - 100.0))
                    .collect();
                if let Some(i) = marquee(ui, "ticker_groups", &cells, &mut offsets[0]) {
                    open_group = Some(board.groups[i].0);
                }
            });

            let movers: Vec<&(String, f64)> = board.gainers.iter().chain(&board.losers).collect();
            let cells: Vec<TickerCell> = movers
                .iter()
                .enumerate()
                .map(|(i, (name, change))| TickerCell {
                    heading: match i {
                        0 if !board.gainers.is_empty() => Some(("high", "급등", theme::CORAL)),
                        i if i == board.gainers.len() => Some(("low", "급락", theme::BLUE)),
                        _ => None,
                    },
                    ..TickerCell::new(theme::item_icon(name), name, *change)
                })
                .collect();
            if let Some(i) = marquee(ui, "ticker_movers", &cells, &mut offsets[1]) {
                open_item = Some(movers[i].0.clone());
            }
        });
        self.ticker_offsets = offsets;

        if let Some(group) = open_group {
            self.select_group(group);
        }
        if let Some(name) = open_item {
            self.selected_group = ItemGroup::All;
            self.selected_item = name;
        }
    }

    fn select_group(&mut self, group: ItemGroup) {
        self.selected_group = group;
        if let Some(first) = self.get_group_items(group).first() {
            self.selected_item = first.clone();
        }
    }

    /// 탭 1: 주요 아이템 시세 뷰
    fn view_market_prices(&mut self, ui: &mut egui::Ui) {
        const GAP: f32 = 10.0;
        const LEFT_WIDTH: f32 = 540.0;

        self.market_board_strip(ui);
        ui.add_space(GAP - ui.spacing().item_spacing.y);

        // 품목 그룹 선택
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (grp, icon) in [
                (ItemGroup::Favorites, "star"),
                (ItemGroup::All, "grid"),
                (ItemGroup::Materials, "log"),
                (ItemGroup::HighValue, "crown"),
                (ItemGroup::MagicStones, "magic"),
                (ItemGroup::SoulStones, "soul"),
                (ItemGroup::Boxes, "box"),
                (ItemGroup::Bags, "bag"),
                (ItemGroup::Remnant, "ghost"),
                (ItemGroup::Frost, "snow"),
                (ItemGroup::Abyss, "wave"),
                (ItemGroup::SevereCold, "ice"),
                (ItemGroup::MyJob, "sword"),
            ] {
                if theme::chip(ui, self.selected_group == grp, icon, grp.label()).clicked() {
                    self.select_group(grp);
                }
            }
        });
        ui.add_space(GAP - ui.spacing().item_spacing.y);

        // 좌우 카드의 위아래 끝을 같은 사각형에서 나눠 맞춘다
        let area = ui.available_rect_before_wrap();
        let (left, right) = area.split_left_right_at_x(area.left() + LEFT_WIDTH);
        let right = right.with_min_x(right.left() + GAP);

        theme::card_in(ui, left, |ui| self.market_item_list(ui));

        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("market_right")
                .max_rect(right)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        egui::ScrollArea::vertical()
            .id_salt("market_right_scroll")
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .show(&mut right_ui, |ui| {
                // 호가·기록 카드 안이 비지 않도록 창 폭에 따라 세 가지로 배치한다
                let (w, h) = (right.width(), right.height());
                let column = w >= 1000.0; // 넓음: 그래프 옆에 세로로 쌓기
                let stacked = w < 640.0; // 좁음: 모두 한 줄로 쌓고 스크롤
                let chart_h = if column { h.max(470.0) } else { (h * 0.47).max(if stacked { 290.0 } else { 230.0 }) };
                let lower_h = if stacked { 230.0 } else { (h - chart_h - GAP).max(230.0) };
                let total_h = match (column, stacked) {
                    (true, _) => chart_h,
                    (_, true) => chart_h + 2.0 * (GAP + lower_h),
                    _ => chart_h + GAP + lower_h,
                };
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, total_h), egui::Sense::hover());

                let (chart, rest) = if column {
                    let (a, b) = rect.split_left_right_at_x(rect.right() - 400.0 - GAP);
                    (a, b.with_min_x(b.left() + GAP))
                } else {
                    let (a, b) = rect.split_top_bottom_at_y(rect.top() + chart_h);
                    (a, b.with_min_y(b.top() + GAP))
                };
                let (detail, history) = if column || stacked {
                    let detail_h = if column { 230.0 } else { lower_h };
                    let (a, b) = rest.split_top_bottom_at_y(rest.top() + detail_h);
                    (a, b.with_min_y(b.top() + GAP))
                } else {
                    let (a, b) = rest.split_left_right_at_fraction(0.51);
                    (a, b.with_min_x(b.left() + GAP))
                };
                theme::card_in(ui, chart, |ui| self.market_chart(ui));
                theme::card_in(ui, detail, |ui| self.market_price_detail(ui));
                theme::card_in(ui, history, |ui| self.market_history(ui));
            });
    }

    /// 시세 탭 왼쪽: 거래소 검색과 품목 목록
    fn market_item_list(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let button_width = 84.0;
            let text_edit = ui.add(
                egui::TextEdit::singleline(&mut self.market_search_keyword)
                    .hint_text("거래소 전체 아이템 검색 & 모니터링 추가")
                    .margin(egui::Margin::symmetric(10.0, 6.0))
                    .desired_width(ui.available_width() - button_width - 28.0),
            );
            if text_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.search_market_online();
            }
            let label = if self.is_searching_market { "검색 중" } else { "검색" };
            let button = theme::icon_button(ui.ctx(), "find", label);
            if ui.add_enabled(!self.is_searching_market, button).clicked() {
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
                        RichText::new(format!("검색 결과: {}건", self.market_search_results.len()))
                            .size(12.0)
                            .color(theme::GOLD),
                    );
                    if !unmonitored_names.is_empty()
                        && ui
                            .small_button(format!("+ 전체 모니터링 추가 ({}건)", unmonitored_names.len()))
                            .clicked()
                    {
                        do_add_all_monitored = true;
                    }
                    if ui.small_button("닫기").clicked() {
                        self.market_search_results.clear();
                    }
                });

                let results_h = ((self.market_search_results.len() as f32) * 26.0 + 12.0)
                    .min(ui.available_height() * 0.45)
                    .max(80.0);
                egui::ScrollArea::vertical()
                    .id_salt("market_search_results_scroll")
                    .drag_to_scroll(false)
                    .auto_shrink([false, false])
                    .max_height(results_h)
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
                                let fav_icon = if is_fav { "star" } else { "star_off" };
                                if ui.add(egui::ImageButton::new(theme::icon(ui.ctx(), fav_icon, 16.0)).frame(false))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(if is_fav { "찜 해제" } else { "찜 목록에 추가 (자동 모니터링)" })
                                    .clicked()
                                {
                                    item_to_toggle_fav_from_search = Some(row.display_name.clone());
                                }

                                // 2. 품목명 & 최저가
                                ui.add(theme::icon(ui.ctx(), theme::item_icon(&row.display_name), 17.0));
                                ui.label(RichText::new(&row.display_name).size(12.0).strong());
                                ui.label(
                                    RichText::new(price_text)
                                        .size(11.0)
                                        .color(theme::AMBER),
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
                                                    .color(theme::MINT),
                                            );
                                        } else if ui.small_button("+ 모니터링").clicked() {
                                            item_to_add_monitored = Some(row.display_name.clone());
                                        }

                                        // 찜 추가/해제 버튼
                                        if is_fav {
                                            if ui.small_button(RichText::new("찜됨").color(theme::GOLD)).clicked() {
                                                item_to_toggle_fav_from_search = Some(row.display_name.clone());
                                            }
                                        } else if ui.small_button("찜 추가").clicked() {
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
            theme::icon_label(ui, "warn", RichText::new(err).size(12.0).color(theme::CORAL));
        }

        let mut items_to_show = self.get_group_items(self.selected_group);
        if self.selected_group == ItemGroup::All {
            sort_by_quantity(&mut items_to_show, &self.quantity_order);
        }
        let period_label = if self.period_days == 0 {
            "전체 기간".to_string()
        } else {
            format!("최근 {}일", self.period_days)
        };
        ui.horizontal(|ui| {
            theme::heading(ui, "list", &format!("{} 목록", self.selected_group.label()), 17.0);
            ui.label(
                RichText::new(format!("{}개 · {}", items_to_show.len(), period_label))
                    .size(12.0)
                    .color(theme::MUTE),
            );
            if let Some(scan) = &self.quantity_scan {
                if ui.add(theme::icon_button(ui.ctx(), "off", "중지")).clicked() {
                    scan.cancel.store(true, Ordering::Relaxed);
                }
                ui.label(
                    RichText::new(format!("매물수량 조회 중 {}/{}", scan.done, scan.total))
                        .size(12.0)
                        .color(theme::AMBER),
                );
            } else if self.is_owner_pc.load(Ordering::Relaxed) // 일반 사용자는 서버에 올라온 수량을 받아 쓴다
                && ui
                .add_enabled(self.cli_connected, theme::icon_button(ui.ctx(), "box", "매물수량 조회"))
                .on_hover_text("지금 보이는 목록의 매물수량을 하나씩 조회합니다. 게임이 끊길 수 있어 누를 때만 조회합니다.")
                .clicked()
            {
                self.quantity_scan_confirm = !self.quantity_scan_confirm;
                self.quantity_scan_msg = None;
            }
        });
        if self.quantity_scan_confirm {
            // 시세가 없는 품목은 매물도 없으므로 부르지 않는다
            let targets: Vec<String> =
                items_to_show.iter().filter(|n| self.get_cached_price(n).is_some()).cloned().collect();
            let secs = (targets.len() as f32 * crate::cli::client::PRICE_DETAIL_MIN_INTERVAL.as_secs_f32()).ceil();
            theme::icon_label(
                ui,
                "warn",
                RichText::new(format!(
                    "{}개를 하나씩 조회해 {} 이상 걸리고, 그동안 게임이 끊기거나 느려질 수 있습니다.",
                    targets.len(),
                    format_duration_short(secs as i64)
                ))
                .size(12.0)
                .color(theme::CORAL),
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!targets.is_empty(), theme::primary_button(ui.ctx(), "box", "조회 시작"))
                    .clicked()
                {
                    self.quantity_scan_confirm = false;
                    self.start_quantity_scan(targets);
                }
                if ui.button("취소").clicked() {
                    self.quantity_scan_confirm = false;
                }
            });
        }
        if let Some(msg) = &self.quantity_scan_msg {
            ui.label(RichText::new(msg).size(12.0).color(theme::MUTE));
        }

        // 기본 품목과 자동으로 찾은 품목은 빼도 다음 수집 때 돌아오므로 직접 추가한 품목만 뺄 수 있다
        let deletable: HashSet<String> = self
            .user_added
            .iter()
            .filter(|_| self.selected_group == ItemGroup::All)
            .filter(|name| !crate::config::DEFAULT_MONITORED_NAMES.contains(&name.as_str()))
            .filter(|name| !crate::config::GROUP_MATERIALS.contains(&name.as_str()))
            .cloned()
            .collect();
        let has_delete = items_to_show.iter().any(|n| deletable.contains(n));
        // 오른쪽 12px은 스크롤바 자리
        let table_w = ui.available_width() - 12.0;

        let (header, _) = ui.allocate_exact_size(egui::vec2(table_w, 22.0), egui::Sense::hover());
        let (col_cur, col_min, col_max, col_qty, _) = compute_market_columns(header.left(), table_w, has_delete);
        let y = header.center().y;
        let small = egui::FontId::proportional(12.0);
        let painter = ui.painter();
        painter.text(egui::pos2(header.left() + 7.0, y), egui::Align2::LEFT_CENTER, "찜", small.clone(), theme::GOLD);
        painter.text(egui::pos2(header.left() + 32.0, y), egui::Align2::LEFT_CENTER, "품목명", small.clone(), theme::MUTE);
        for (x, icon, text, color) in [
            (col_cur, "coin", "현재가", theme::AMBER),
            (col_min, "low", "기간 최저", theme::MINT),
            (col_max, "high", "기간 최고", theme::CORAL),
            (col_qty, "box", "매물수량", theme::BLUE),
        ] {
            let rect = painter.text(egui::pos2(x, y), egui::Align2::RIGHT_CENTER, text, small.clone(), color);
            let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() - 10.0, y), egui::vec2(13.0, 13.0));
            theme::icon(ui.ctx(), icon, 13.0).paint_at(ui, icon_rect);
            if icon == "box" {
                ui.interact(rect.union(icon_rect), ui.id().with("quantity_header"), egui::Sense::hover())
                    .on_hover_text("가장 싼 3단계 가격에 나와 있는 개수입니다. 그보다 비싼 매물은 게임이 알려 주지 않습니다.");
            }
        }

        let mut item_to_remove: Option<String> = None;
        let mut item_to_toggle_fav: Option<String> = None;

        // 전광판 때문에 화면을 자주 다시 그리므로 보이는 줄만 그린다
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("market_items_list_scroll")
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .show_rows(ui, 27.0, items_to_show.len(), |ui, visible| {
                for name in &items_to_show[visible] {
                    let is_selected = self.selected_item == *name;
                    let price_str = |p: Option<i64>| p.map_or_else(|| "-".to_string(), format_number);
                    let (p_min, p_max) = self.get_period_min_max(name);
                    let cur_price = self.get_cached_price(name);
                    let quantity = self.latest_quantity(name);

                    ui.push_id(name, |ui| {
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(table_w, 27.0), egui::Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let base_x = rect.left();
                        let center_y = rect.center().y;
                        let (col_cur, col_min, col_max, col_qty, del_left) =
                            compute_market_columns(base_x, table_w, has_delete);

                        let bg_color = if is_selected {
                            theme::SELECTED
                        } else if resp.hovered() {
                            theme::FIELD
                        } else {
                            Color32::TRANSPARENT
                        };
                        ui.painter().rect_filled(rect, 8.0, bg_color);

                        // 찜 토글
                        let is_fav = self.is_favorite(name);
                        let fav_rect = egui::Rect::from_min_max(
                            egui::pos2(base_x + 2.0, rect.top() + 2.0),
                            egui::pos2(base_x + 26.0, rect.bottom() - 2.0),
                        );
                        let fav_resp = ui
                            .interact(fav_rect, ui.id().with("fav_btn"), egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(if is_fav { "찜 해제" } else { "관심 장비로 찜하기" });
                        let fav_icon = if is_fav { "star" } else { "star_off" };
                        theme::icon(ui.ctx(), fav_icon, 16.0).paint_at(
                            ui,
                            egui::Rect::from_center_size(fav_rect.center(), egui::vec2(16.0, 16.0)),
                        );

                        // 사용자가 추가한 품목만 삭제 가능
                        let mut del_clicked = false;
                        if deletable.contains(name) {
                            let del_rect = egui::Rect::from_min_max(
                                egui::pos2(del_left, rect.top() + 4.0),
                                egui::pos2(rect.right() - 4.0, rect.bottom() - 4.0),
                            );
                            let del_resp = ui
                                .interact(del_rect, ui.id().with("del_btn"), egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let (del_bg, del_text) = if del_resp.hovered() {
                                (theme::CORAL, theme::BG)
                            } else {
                                (theme::HOVER, theme::INK)
                            };
                            ui.painter().rect_filled(del_rect, 6.0, del_bg);
                            ui.painter().text(
                                del_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "삭제",
                                egui::FontId::proportional(11.0),
                                del_text,
                            );
                            del_clicked = del_resp.clicked();
                            del_resp.on_hover_text("직접 추가한 품목을 목록에서 뺍니다. 찜과 시세 기록은 지우지 않습니다.");
                        }

                        if del_clicked {
                            item_to_remove = Some(name.clone());
                        } else if fav_resp.clicked() {
                            item_to_toggle_fav = Some(name.clone());
                        } else if resp.clicked() {
                            self.selected_item = name.clone();
                        }

                        // 품목 아이콘과 이름 (길면 … 처리하고 마우스를 올리면 전체 표시)
                        theme::icon(ui.ctx(), theme::item_icon(name), 18.0).paint_at(
                            ui,
                            egui::Rect::from_center_size(egui::pos2(base_x + 40.0, center_y), egui::vec2(18.0, 18.0)),
                        );
                        let name_x = base_x + 55.0;
                        let font = if is_selected { theme::semibold(13.0) } else { egui::FontId::proportional(13.0) };
                        let mut job = egui::text::LayoutJob::simple_singleline(strip_zz_suffix(name).to_string(), font, theme::INK);
                        job.wrap = egui::text::TextWrapping::truncate_at_width((col_cur - 62.0 - name_x).max(60.0));
                        let galley = ui.painter().layout_job(job);
                        if galley.elided {
                            resp.on_hover_text(strip_zz_suffix(name));
                        }
                        ui.painter().galley(
                            egui::pos2(name_x, center_y - galley.size().y / 2.0),
                            galley,
                            theme::INK,
                        );

                        for (x, text, font, color) in [
                            (col_cur, price_str(cur_price), theme::semibold(13.0), theme::AMBER),
                            (col_min, price_str(p_min), egui::FontId::proportional(13.0), theme::MINT),
                            (col_max, price_str(p_max), egui::FontId::proportional(13.0), theme::CORAL),
                            (col_qty, price_str(quantity), egui::FontId::proportional(13.0), theme::BLUE),
                        ] {
                            ui.painter().text(egui::pos2(x, center_y), egui::Align2::RIGHT_CENTER, text, font, color);
                        }
                    });
                }
            });

        if let Some(del_name) = item_to_remove {
            self.remove_item_from_monitored(&del_name);
        }
        if let Some(fav_item) = item_to_toggle_fav {
            self.toggle_favorite(&fav_item);
        }
    }

    /// 시세 탭 오른쪽 위: 단일 품목 또는 그룹 비교 그래프
    fn market_chart(&mut self, ui: &mut egui::Ui) {
        let current_group = self.selected_group;
        let is_group_mode = current_group != ItemGroup::All;
        let mut group_items = self.get_group_items(current_group);
        // 혼자 수십 배 비싸 나머지 선이 바닥에 붙으므로 고가템 비교에서는 뺀다
        if current_group == ItemGroup::HighValue {
            group_items.retain(|n| n != crate::config::DRAGON_SCALE);
        }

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
        let excluded_hint = if current_group == ItemGroup::HighValue { "용비늘 제외 · " } else { "" };
        // 좁은 카드에서는 긴 품목명과 가격이 한 줄에 들어가지 않아 가격을 아래 줄로 내린다
        let two_rows = !is_group_mode && ui.available_width() < 600.0;
        let price_and_period = |ui: &mut egui::Ui| {
            if let Some(price) = self.get_cached_price(&self.selected_item) {
                theme::icon_label(
                    ui,
                    "coin",
                    RichText::new(format!("현재 최저가: {} 데카", format_number(price)))
                        .font(theme::semibold(16.0))
                        .color(theme::AMBER),
                );
            }
            ui.add(egui::Label::new(RichText::new(&period_hint).size(12.0).color(theme::MUTE)).truncate());
        };
        ui.horizontal(|ui| {
            if is_group_mode {
                let sub_hint = if is_truncated {
                    format!("({}변동량 상위 5개 품목 / 총 {}개 중) {}", excluded_hint, group_items.len(), period_hint)
                } else {
                    format!("(동일 카테고리 품목 간 다중 라인 상호 비교) {}", period_hint)
                };
                theme::heading(ui, "chart", &format!("{} 비교 분석", current_group.label()), 20.0);
                ui.add(egui::Label::new(RichText::new(sub_hint).size(12.0).color(theme::MUTE)).truncate());
            } else {
                theme::heading(ui, theme::item_icon(&self.selected_item), &self.selected_item, 20.0);
                if !two_rows {
                    price_and_period(ui);
                }
            }
        });
        if two_rows {
            ui.horizontal(price_and_period);
        }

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

        let line_color = |idx: usize, name: &String| {
            const COLORS: [Color32; 5] = [theme::AMBER, theme::BLUE, theme::MINT, theme::CORAL, theme::LILAC];
            if most_volatile_item.as_ref() == Some(name) { theme::GOLD } else { COLORS[idx % COLORS.len()] }
        };
        if is_group_mode {
            // 범례를 그래프 안에 두면 선을 가리므로 위에 따로 적는다
            ui.spacing_mut().interact_size.y = 0.0; // 줄 높이를 글자에 맞춘다
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(14.0, 2.0);
                for (idx, name) in display_items.iter().enumerate() {
                    let price = self.get_cached_price(name).map_or_else(|| "시세없음".to_string(), format_number);
                    let mark = if most_volatile_item.as_ref() == Some(name) { " · 변동 최대" } else { "" };
                    let galley = ui.painter().layout_no_wrap(
                        format!("{name} {price}{mark}"),
                        egui::FontId::proportional(12.0),
                        theme::INK,
                    );
                    let size = egui::vec2(galley.size().x + 14.0, galley.size().y);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().circle_filled(rect.left_center() + egui::vec2(4.0, 0.0), 4.0, line_color(idx, name));
                    ui.painter().galley(rect.left_top() + egui::vec2(14.0, 0.0), galley, theme::INK);
                }
            });
        }

        let plot_id = if is_group_mode {
            format!("market_plot_group_{:?}_{}", current_group, self.period_days)
        } else {
            format!("market_plot_item_{}_{}", self.selected_item, self.period_days)
        };

        let data_x = display_items
            .iter()
            .flat_map(|name| self.build_plot_points(name).points().iter().map(|p| p.x).collect::<Vec<_>>())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
        let (plot_w, plot_h) = (ui.available_width() - 60.0, ui.available_height() - 24.0);
        let always_visible = egui::Rangef::new(1.0, 2.0); // 기본값은 눈금이 좁을수록 글자가 흐려진다
        let plot = Plot::new(plot_id)
            .height(ui.available_height())
            .show_background(false)
            .show_grid(false) // 옅은 기준선을 아래에서 직접 그린다
            .include_y(y_include_min) // 변동량 가시성을 살리는 최적 하한선 (음수 방지)
            .include_y(y_include_max) // 변동량 가시성을 살리는 최적 상한선
            .x_grid_spacer(move |input| grid_marks(input.bounds, time_step(input.bounds, plot_w)))
            .y_grid_spacer(move |input| grid_marks(input.bounds, price_step(input.bounds, plot_h)))
            .custom_x_axes(vec![egui_plot::AxisHints::new_x().label_spacing(always_visible)])
            .custom_y_axes(vec![egui_plot::AxisHints::new_y().label_spacing(always_visible)])
            .x_axis_formatter(move |mark, _range| {
                // 마지막 기록 뒤의 날짜는 글자가 카드 밖으로 넘친다
                if mark.value > data_x.1 {
                    return String::new();
                }
                let format = if mark.value % DAY_SECS == 0.0 { "%m/%d" } else { "%H:%M" };
                format_plot_time(mark.value, format)
            })
            .y_axis_formatter(|mark, _range| {
                if mark.value < 0.0 { String::new() } else { format_number(mark.value as i64) }
            })
            .label_formatter(|name, point| {
                let detail = format!(
                    "{}\n{} 데카",
                    format_plot_time(point.x, "%m/%d %H:%M"),
                    format_number(point.y.round() as i64)
                );
                if name.is_empty() { detail } else { format!("{name}\n{detail}") }
            });
        plot
            .show(ui, |plot_ui| {
                let bounds = plot_ui.plot_bounds();
                let (x_range, y_range) = ((bounds.min()[0], bounds.max()[0]), (bounds.min()[1], bounds.max()[1]));
                // 첫 프레임의 범위는 데이터와 무관해서, 데이터 구간으로 자르지 않으면 선이 화면을 1970년까지 넓힌다
                let clip = |a: (f64, f64), b: (f64, f64)| (a.0.max(b.0), a.1.min(b.1));
                for mark in grid_marks(clip(x_range, data_x), time_step(x_range, plot_w)) {
                    plot_ui.vline(egui_plot::VLine::new(mark.value).color(theme::FIELD).width(1.0_f32));
                }
                for mark in grid_marks(clip(y_range, (y_include_min, y_include_max)), price_step(y_range, plot_h)) {
                    plot_ui.hline(egui_plot::HLine::new(mark.value).color(theme::HOVER).width(1.0_f32));
                }

                if is_group_mode {
                    // 상위 5개 품목만 렌더링 (범례 넘침 완전 방지)
                    for (idx, item_name) in display_items.iter().enumerate() {
                        let snaps = self.get_filtered_snapshots(item_name);
                        if !snaps.is_empty() {
                            let points = self.build_plot_points(item_name);

                            let is_highest_vol = most_volatile_item.as_ref() == Some(item_name);
                            let line_width = if is_highest_vol { 3.5_f32 } else { 1.8_f32 };
                            plot_ui.line(
                                Line::new(points)
                                    .name(item_name)
                                    .color(line_color(idx, item_name))
                                    .width(line_width),
                            );
                        }
                    }
                } else {
                    let snaps = self.get_filtered_snapshots(&self.selected_item);
                    if !snaps.is_empty() {
                        let points = self.build_plot_points(&self.selected_item);
                        let last = points.points().last().map(|p| [p.x, p.y]);
                        plot_ui.line(Line::new(points).color(theme::AMBER).width(2.6_f32));
                        if let Some(last) = last {
                            plot_ui.points(egui_plot::Points::new(vec![last]).color(theme::AMBER).radius(4.5_f32));
                        }
                    }
                }
            });
    }

    /// 시세 탭 오른쪽 아래: 호가 3단계와 평균 거래가 (품목을 고르면 자동 조회, 1초당 1회 제한)
    fn market_price_detail(&mut self, ui: &mut egui::Ui) {
        if strip_zz_suffix(&self.price_detail_item) != strip_zz_suffix(&self.selected_item) {
            self.price_detail_seq = self.price_detail_seq.wrapping_add(1);
            self.price_detail_item = self.selected_item.clone();
            self.price_detail_result = None;
            self.price_detail_error = None;
            self.is_loading_price_detail = false;
        }
        let needs_fetch = self.cli_connected
            && !self.is_loading_price_detail
            && self.price_detail_result.is_none()
            && self.price_detail_error.is_none();
        if needs_fetch {
            // 품목을 빠르게 넘겨 볼 때는 제한 시간이 지난 뒤 마지막에 고른 품목만 조회한다
            let wait = self
                .last_price_detail_fetch_at
                .map_or(std::time::Duration::ZERO, |t| crate::cli::client::PRICE_DETAIL_MIN_INTERVAL.saturating_sub(t.elapsed()));
            if wait.is_zero() {
                let target = self.selected_item.clone();
                self.fetch_price_detail(&target);
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }
        ui.horizontal(|ui| {
            theme::heading(ui, "bolt", "호가 상세", 16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.is_loading_price_detail { "조회 중..." } else { "새로고침" };
                let button = theme::icon_button(ui.ctx(), "refresh", label);
                if ui
                    .add_enabled(!self.is_loading_price_detail, button)
                    .on_hover_text("인게임 거래소의 최근 평균 거래가와 최저 3단계 호가·수량을 조회합니다 (1초당 1회)")
                    .clicked()
                {
                    let target = self.selected_item.clone();
                    self.fetch_price_detail(&target);
                }
            });
        });

        if let Some(err) = &self.price_detail_error {
            insight(ui, "warn", RichText::new(err).size(12.0).color(theme::CORAL));
        }

        let Some(detail) = &self.price_detail_result else {
            if self.price_detail_error.is_none() {
                let hint = if self.cli_connected {
                    "호가를 불러오는 중입니다."
                } else {
                    "게임이 연결되면 고른 품목의 호가가 자동으로 표시됩니다."
                };
                ui.label(RichText::new(hint).color(theme::MUTE));
            }
            return;
        };

        if let Some(avg) = detail.average_unit_price {
            ui.horizontal_wrapped(|ui| {
                theme::icon_label(
                    ui,
                    "chart",
                    RichText::new(format!("평균 거래가: {} 데카", format_number(avg)))
                        .font(theme::semibold(13.0))
                        .color(theme::BLUE),
                );
                if let Some(min_ask) = detail.min_ask_unit_price.filter(|_| avg > 0) {
                    let diff_pct = ((min_ask - avg) as f64 / avg as f64) * 100.0;
                    let (word, color) = if diff_pct <= -5.0 {
                        ("저평가", theme::MINT)
                    } else if diff_pct >= 5.0 {
                        ("고평가", theme::CORAL)
                    } else {
                        ("적정", theme::AMBER)
                    };
                    ui.label(
                        RichText::new(format!("{:+.1}% {}", diff_pct, word))
                            .font(theme::semibold(13.0))
                            .color(color),
                    );
                }
            });
        }
        if let (Some(min_a), Some(max_a)) = (detail.min_ask_unit_price, detail.max_ask_unit_price) {
            theme::icon_label(
                ui,
                "tag",
                RichText::new(format!("매물 범위: {} ~ {} 데카", format_number(min_a), format_number(max_a))),
            );
        } else {
            theme::icon_label(ui, "off", RichText::new("현재 매물 품절").color(theme::CORAL));
        }

        if !detail.price_tiers.is_empty() {
            let w = ui.available_width();
            let columns = [
                (0.0, egui::Align2::LEFT_CENTER),
                (w * 0.44, egui::Align2::RIGHT_CENTER),
                (w * 0.66, egui::Align2::RIGHT_CENTER),
                (w, egui::Align2::RIGHT_CENTER),
            ];
            let row = |ui: &mut egui::Ui, cells: [(String, egui::FontId, Color32); 4]| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 21.0), egui::Sense::hover());
                for ((x, align), (text, font, color)) in columns.into_iter().zip(cells) {
                    ui.painter().text(egui::pos2(rect.left() + x, rect.center().y), align, text, font, color);
                }
            };
            let small = egui::FontId::proportional(12.0);
            let body = egui::FontId::proportional(13.0);
            row(ui, ["호가 단계", "단가 (데카)", "수량", "구간 소계"].map(|t| (t.to_string(), small.clone(), theme::MUTE)));
            for (i, tier) in detail.price_tiers.iter().enumerate() {
                let subtotal = tier.unit_price.saturating_mul(tier.count);
                row(
                    ui,
                    [
                        (format!("{}순위", i + 1), body.clone(), theme::INK),
                        (format_number(tier.unit_price), theme::semibold(13.0), theme::AMBER),
                        (format!("{}개", format_number(tier.count)), body.clone(), theme::INK),
                        (format!("{} 데카", format_number(subtotal)), body.clone(), theme::MUTE),
                    ],
                );
            }
        }
    }

    /// 시세 탭 오른쪽 아래: 선택 품목의 최저가가 바뀐 기록 (ZZ 호환)
    fn market_history(&mut self, ui: &mut egui::Ui) {
        theme::heading(ui, "scroll", "최근 최저가 수집 기록", 16.0);
        // 그룹 비교 중에는 그래프 제목에 품목명이 없으므로 여기서 알려 준다
        if self.selected_group != ItemGroup::All {
            ui.add(egui::Label::new(RichText::new(&self.selected_item).size(12.0).color(theme::MUTE)).truncate());
        }

        let w = ui.available_width() - 12.0;
        let price_x = w * 0.62;
        let row = |ui: &mut egui::Ui| ui.allocate_exact_size(egui::vec2(w, 23.0), egui::Sense::hover()).0;

        let rect = row(ui);
        for (x, align, text) in [
            (0.0, egui::Align2::LEFT_CENTER, "수집 일시"),
            (price_x, egui::Align2::RIGHT_CENTER, "최저가 (데카)"),
            (price_x + 70.0, egui::Align2::RIGHT_CENTER, "매물수량"),
        ] {
            ui.painter().text(
                egui::pos2(rect.left() + x, rect.center().y),
                align,
                text,
                egui::FontId::proportional(12.0),
                theme::MUTE,
            );
        }

        let snaps_list = self.get_filtered_snapshots(&self.selected_item);
        egui::ScrollArea::vertical()
            .id_salt("market_history_table_scroll")
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let records = self
                    .quantities
                    .get(strip_zz_suffix(&self.selected_item))
                    .map_or(&[][..], Vec::as_slice);
                let mut next_change: Option<&str> = None;
                for s in price_changes(snaps_list).into_iter().take(15) {
                    let (quantity, color) = if s.in_stock {
                        let quantity = quantity_between(records, &s.scraped_at, next_change);
                        (quantity.map_or_else(|| "-".to_string(), format_number), theme::BLUE)
                    } else {
                        ("품절".to_string(), theme::CORAL)
                    };
                    next_change = Some(&s.scraped_at);
                    let rect = row(ui);
                    let (x, y) = (rect.left(), rect.center().y);
                    let body = egui::FontId::proportional(13.0);
                    ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, &s.scraped_at, body.clone(), theme::INK);
                    ui.painter().text(
                        egui::pos2(x + price_x, y),
                        egui::Align2::RIGHT_CENTER,
                        format_number(s.min_unit_price),
                        theme::semibold(13.0),
                        theme::AMBER,
                    );
                    ui.painter().text(egui::pos2(x + price_x + 70.0, y), egui::Align2::RIGHT_CENTER, quantity, body, color);
                }
            });
    }

    /// 탭 2: 제작 아이템 계산기 뷰 (단일 상세 vs 전품목 기회비용 일괄 비교)
    fn view_craft_calculator(&mut self, ui: &mut egui::Ui) {
        // 상단 뷰 모드 전환 & 재고 기준 안내 바
        ui.horizontal(|ui| {
            let is_single = self.craft_view_mode == CraftViewMode::SingleDetail;
            if theme::chip(ui, is_single, "find", "단일 레시피 상세").clicked() {
                self.craft_view_mode = CraftViewMode::SingleDetail;
            }

            let is_all = self.craft_view_mode == CraftViewMode::AllItemsCompare;
            if theme::chip(ui, is_all, "chart", "전품목 매각·제작 기회비용 일괄 비교").clicked() {
                self.craft_view_mode = CraftViewMode::AllItemsCompare;
                self.recalculate_all_recipes();
            }

            ui.separator();

            if self.cli_connected {
                theme::icon_label(
                    ui,
                    "ok",
                    RichText::new("실시간 인벤토리 연동 중 (거래소 수수료 10% 기준)")
                        .size(11.5)
                        .color(theme::MINT),
                );
            } else {
                theme::icon_label(
                    ui,
                    "warn",
                    RichText::new("게임 미연동 — 과거 동기화 재고 기준 (수수료 10% 공제)")
                        .size(11.5)
                        .color(theme::AMBER),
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
                theme::checkbox(ui, &mut self.job_only_filter,
                    RichText::new(format!("내 직업({}) 전용 장비만 보기", self.job_name))
                        .color(theme::MINT)
                        .strong(),
                );
                if prev_job_filter != self.job_only_filter {
                    self.select_first_filtered_recipe();
                }

                ui.add_space(4.0);

                // 2. 분류 필터 (전체 + 장비 시리즈)
                ui.horizontal(|ui| {
                    ui.label(RichText::new("분류:").size(11.0).color(theme::MUTE));
                    for cat in CRAFT_GRADES {
                        if ui
                            .selectable_label(self.craft_grade_filter == cat, cat)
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
                    ui.label(RichText::new("부위:").size(11.0).color(theme::MUTE));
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
                        .color(theme::BLUE),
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

                            let resp = ui
                                .horizontal(|ui| {
                                    ui.add(theme::icon(ui.ctx(), theme::item_icon(&rec.display_name), 18.0));
                                    ui.selectable_label(is_sel, &rec.display_name)
                                })
                                .inner;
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
                        theme::heading(ui, theme::item_icon(&recipe.display_name), &recipe.display_name, 20.0);

                        ui.label(
                            RichText::new(format!(
                                "(성공률: {}% / 대성공: {}%)",
                                format_rate(norm_succ),
                                format_rate(norm_crit)
                            ))
                            .color(theme::MUTE),
                        );

                        if let Some((craftable, reason)) =
                            self.craft_status_cache.get(strip_zz_suffix(&recipe.display_name))
                        {
                            if *craftable {
                                ui.label(
                                    RichText::new("[제작 가능]")
                                        .size(12.0)
                                        .strong()
                                        .color(theme::MINT),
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
                                        .color(theme::CORAL),
                                );
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("제작 횟수:");
                        if ui.button(" - ").clicked() {
                            self.craft_quantity = (self.craft_quantity - 1).max(1);
                            self.recalculate_cost();
                            self.recalculate_all_recipes();
                        }
                        ui.label(
                            RichText::new(format!("{} 회", self.craft_quantity))
                                .size(15.0)
                                .strong(),
                        );
                        if ui.button(" + ").clicked() {
                            self.craft_quantity = (self.craft_quantity + 1).min(99);
                            self.recalculate_cost();
                            self.recalculate_all_recipes();
                        }
                        ui.add_space(12.0);
                        if theme::checkbox(ui, &mut self.craft_consider_success,
                                RichText::new("성공률 감안").size(12.0).strong(),
                            )
                            .on_hover_text("성공률 미달 시 추가 시도 비용(1/성공률)을 제작비 기대값에 반영합니다.")
                            .changed()
                        {
                            self.recalculate_cost();
                            self.recalculate_all_recipes();
                        }
                        if theme::checkbox(ui, &mut self.craft_consider_critical,
                                RichText::new("대성공 감안 (+1개)").size(12.0),
                            )
                            .on_hover_text("대성공 시 완제품 2개 산출 기대값을 반영하여 소요 시도 횟수를 절감합니다.")
                            .changed()
                        {
                            self.recalculate_cost();
                            self.recalculate_all_recipes();
                        }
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
                                    theme::BLUE,
                                    format!("투입분 매각(90%): {} 데카", format_number(calc.owned_materials_sell_net)),
                                )
                            } else {
                                (
                                    format!("{} 데카", format_number(net_buy)),
                                    theme::BLUE,
                                    format!("투입분 매각(90%): {} 데카 차감", format_number(calc.owned_materials_sell_net)),
                                )
                            }
                        } else {
                            (
                                "-".to_string(),
                                theme::MUTE,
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

                        let cards = [
                            ("tag", "A. 완제품 마켓 최저가", finished_str, theme::BLUE, "완제품 즉시 구매가".to_string()),
                            ("basket_amber", "B. 전량 구매 제작비", full_craft_str, theme::AMBER, b_sub_text.to_string()),
                            ("hammer", "C. 부족분 실구매액 (제작)", actual_craft_str, theme::MINT, c_sub_text.to_string()),
                            ("coin", "D. 재료매각(90%) 후 구매", sell_buy_str, sell_buy_color, d_sub_text),
                        ];
                        // 폭이 모자라면 2개씩 두 줄로 배치
                        let per_row = if ui.available_width() < 820.0 { 2 } else { 4 };
                        for row in cards.chunks(per_row) {
                            ui.columns(per_row, |cols| {
                                for (col, (icon, label, value, color, sub)) in cols.iter_mut().zip(row) {
                                    theme::card().show(col, |ui| {
                                        ui.set_width(ui.available_width());
                                        theme::icon_label(ui, icon, RichText::new(*label).size(12.0).color(theme::MUTE));
                                        ui.label(RichText::new(value).size(16.5).strong().color(*color));
                                        ui.label(RichText::new(sub).size(10.5).color(theme::DIM));
                                    });
                                }
                            });
                        }

                        ui.add_space(8.0);

                        // 기회비용 반영 추천 판정 배너 (제작 유리=초록 / 매각후구매 유리=스카이블루 / 시세미수집·불가=빨강)
                        let verdict_text = &calc.recommendation;
                        let (tag_icon, tag, tag_color, banner_bg, banner_stroke) = if calc.has_missing_prices || calc.craft_advantage_over_sell_buy.is_none() {
                            (
                                "warn",
                                "주의",
                                theme::GOLD,
                                Color32::from_rgb(52, 30, 27),
                                Color32::from_rgb(122, 70, 60),
                            )
                        } else {
                            let adv = calc.craft_advantage_over_sell_buy.unwrap_or(0);
                            if adv > 0 {
                                (
                                    "hammer",
                                    "제작 추천",
                                    theme::MINT,
                                    Color32::from_rgb(24, 48, 37),
                                    Color32::from_rgb(62, 112, 86),
                                )
                            } else if adv < 0 {
                                (
                                    "basket_amber",
                                    "매각·구매 추천",
                                    theme::BLUE,
                                    Color32::from_rgb(28, 38, 60),
                                    Color32::from_rgb(70, 96, 145),
                                )
                            } else {
                                (
                                    "hold",
                                    "동일",
                                    theme::MUTE,
                                    theme::FIELD,
                                    theme::LINE,
                                )
                            }
                        };

                        egui::Frame::none()
                            .fill(banner_bg)
                            .stroke(Stroke::new(1.0_f32, banner_stroke))
                            .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                            .rounding(10.0)
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    theme::icon_label(ui, tag_icon, RichText::new(tag).font(theme::semibold(14.0)).color(tag_color));
                                    ui.label(RichText::new(verdict_text).size(13.5).strong().color(theme::INK));
                                });

                                if calc.can_buy_with_used_owned || calc.can_buy_with_all_owned {
                                    ui.add_space(4.0);
                                    let buy_badge = if calc.can_buy_with_used_owned {
                                        format!(
                                            "보유 재료(제작 투입분)만 팔아도(수수료 10% 후 {} 데카) 완제품 즉시 구매 가능!",
                                            format_number(calc.owned_materials_sell_net)
                                        )
                                    } else {
                                        format!(
                                            "이 레시피의 보유 재료 전량 매각 시(수수료 10% 후 {} 데카) 완제품 구매 가능 (투입분 기준 {} 데카)",
                                            format_number(calc.all_owned_materials_sell_net),
                                            format_number(calc.owned_materials_sell_net)
                                        )
                                    };
                                    theme::icon_label(
                                        ui,
                                        "coin",
                                        RichText::new(buy_badge)
                                            .size(12.0)
                                            .strong()
                                            .color(theme::GOLD),
                                    );
                                }
                            });

                        ui.add_space(10.0);
                        ui.separator();

                        // 필수 재료 상세 명세 테이블
                        ui.horizontal(|ui| {
                            theme::heading(ui, "list", "필수 재료 최저가 및 매각(90%) 기회비용 명세", 16.0);
                            let note = RichText::new("(보유량: 내가방 + 내창고 + 공용창고 합산, 잠금 제외)")
                                .size(11.0)
                                .color(theme::BLUE);
                            ui.add(egui::Label::new(note).truncate());
                        });

                        let table_height = (total_height - 305.0).max(320.0);
                        egui::ScrollArea::both()
                            .id_salt("craft_materials_table_scroll")
                            .drag_to_scroll(false)
                            .auto_shrink([false, false])
                            .min_scrolled_height(table_height)
                            .max_height(table_height)
                            .show(ui, |ui| {
                                egui::Grid::new("craft_ingredients_grid")
                                    .striped(true)
                                    .min_col_width(82.0)
                                    .spacing([18.0, 2.0])
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("재료명").strong().color(theme::MUTE));
                                        ui.label(RichText::new("필요 수량").strong().color(theme::MUTE));
                                        ui.label(RichText::new("보유량").strong().color(theme::MUTE));
                                        ui.label(RichText::new("부족 수량").strong().color(theme::MUTE));
                                        ui.label(RichText::new("최저가(단가)").strong().color(theme::MUTE));
                                        ui.label(RichText::new("부족분 구매비").strong().color(theme::MUTE));
                                        ui.label(RichText::new("보유분 매각(90%)").strong().color(theme::BLUE));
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

                                            theme::icon_label(ui, theme::item_icon(&ing.display_name), RichText::new(&ing.display_name));
                                            let req_str = if calc.consider_success || calc.consider_critical {
                                                format!("{}개 (기대: {}개)", ing.total_required, ing.expected_required)
                                            } else {
                                                format!("{}개", ing.total_required)
                                            };
                                            ui.label(req_str);

                                            let owned_label = ui.label(
                                                RichText::new(format!("{} 개", ing.owned_count))
                                                    .color(theme::BLUE)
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
                                                        theme::CORAL
                                                    } else {
                                                        theme::MINT
                                                    }),
                                            );
                                            ui.label(unit_price_str);
                                            ui.label(
                                                RichText::new(cost_str)
                                                    .strong()
                                                    .color(theme::AMBER),
                                            );
                                            ui.label(
                                                RichText::new(sell_net_str)
                                                    .strong()
                                                    .color(theme::BLUE),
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
            theme::checkbox(ui, &mut self.job_only_filter,
                RichText::new(format!("내 직업({})", self.job_name))
                    .color(theme::MINT)
                    .strong(),
            );
            ui.separator();

            ui.label(RichText::new("분류:").size(11.0).color(theme::MUTE));
            for cat in CRAFT_GRADES {
                if ui.selectable_label(self.craft_grade_filter == cat, cat).clicked() {
                    self.craft_grade_filter = cat.to_string();
                }
            }
            ui.separator();

            ui.label(RichText::new("부위:").size(11.0).color(theme::MUTE));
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

            // 좁은 창에서 제작 횟수 버튼이 두 줄로 갈라지지 않게 통째로 다음 줄로 내린다
            if ui.available_size_before_wrap().x < 250.0 {
                ui.end_row();
            }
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

            if theme::checkbox(ui, &mut self.craft_consider_success, "성공률").changed() {
                self.recalculate_cost();
                self.recalculate_all_recipes();
            }
            if theme::checkbox(ui, &mut self.craft_consider_critical, "대성공").changed() {
                self.recalculate_cost();
                self.recalculate_all_recipes();
            }
        });

        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("정렬:").strong().color(theme::MUTE));
            let sort_opts = [
                (AllCraftSortMode::BuyAdvantage, "basket_amber", "매각 후 완제품 구매 유리순"),
                (AllCraftSortMode::CraftAdvantage, "hammer", "보유재료 직접 제작 유리순"),
                (AllCraftSortMode::SellSurplus, "coin", "매각 잉여금순"),
            ];
            for (mode, icon, label) in sort_opts {
                if theme::chip(ui, self.all_craft_sort_mode == mode, icon, label).clicked() {
                    self.all_craft_sort_mode = mode;
                }
            }

            if self.is_calculating_all {
                ui.label(RichText::new("계산 중...").size(11.0).color(theme::GOLD));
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
            theme::card().show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                theme::icon_label(ui, "coin", RichText::new("보유재료 매각만으로 구매 가능").size(12.0).color(theme::GOLD));
                ui.label(
                    RichText::new(format!("{}개 (전량 매각 시 {}개)", can_buy_used_count, can_buy_all_count))
                        .size(16.0)
                        .strong()
                        .color(theme::INK),
                );
                if let Some(top) = top_surplus {
                    ui.label(
                        RichText::new(format!("최대 잉여: {} (+{} 데카)", top.display_name, format_number(top.owned_sell_surplus.unwrap_or(0))))
                            .size(10.5)
                            .color(theme::MINT),
                    );
                } else {
                    ui.label(RichText::new("투입 보유 재료 90% 매각액 >= 완제품가").size(10.5).color(theme::MUTE));
                }
            });

            theme::card().show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                theme::icon_label(ui, "basket_amber", RichText::new("재료 매각 후 완제품 구매 유리").size(12.0).color(theme::BLUE));
                ui.label(
                    RichText::new(format!("{}개 품목", buy_better_count))
                        .size(16.0)
                        .strong()
                        .color(theme::BLUE),
                );
                ui.label(RichText::new("재료를 90%에 팔고 완제품을 사는 게 더 저렴").size(10.5).color(theme::MUTE));
            });

            theme::card().show(&mut cols[2], |ui| {
                ui.set_width(ui.available_width());
                theme::icon_label(ui, "hammer", RichText::new("보유재료로 직접 제작 유리").size(12.0).color(theme::MINT));
                ui.label(
                    RichText::new(format!("{}개 품목", craft_better_count))
                        .size(16.0)
                        .strong()
                        .color(theme::MINT),
                );
                ui.label(RichText::new("수수료 10% 감안 시 보유재료로 직접 제작 추천").size(10.5).color(theme::MUTE));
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
                    .spacing([14.0, 2.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("품목명 (클릭 상세)").strong().color(theme::MUTE));
                        ui.label(RichText::new("완제품 최저가").strong().color(theme::BLUE));
                        ui.label(RichText::new("투입재료 매각(90%)").strong().color(theme::BLUE));
                        ui.label(RichText::new("부족분 구매비").strong().color(theme::AMBER));
                        ui.label(RichText::new("매각후 구매 순부담").strong().color(theme::INK));
                        ui.label(RichText::new("매각만으로 구매?").strong().color(theme::GOLD));
                        ui.label(RichText::new("추천 & 실질 차액").strong().color(theme::INK));
                        ui.end_row();

                        for row in &rows {
                            ui.horizontal(|ui| {
                                ui.add(theme::icon(ui.ctx(), theme::item_icon(&row.display_name), 18.0));
                                if ui.selectable_label(false, &row.display_name).clicked() {
                                    jump_to_recipe = Some(row.display_name.clone());
                                }
                            });

                            let prod_str = row.product_total_market_price.map_or_else(|| "매물없음".to_string(), |p| format!("{} 데카", format_number(p)));
                            ui.label(RichText::new(prod_str).color(theme::BLUE));

                            ui.label(
                                RichText::new(format!("{} 데카", format_number(row.owned_materials_sell_net)))
                                    .color(theme::BLUE),
                            ).on_hover_text(format!("보유 재고 전량 매각 시: {} 데카", format_number(row.all_owned_materials_sell_net)));

                            ui.label(
                                RichText::new(format!("{} 데카", format_number(row.user_inventory_gap_cost)))
                                    .color(theme::AMBER),
                            );

                            let net_buy_str = match row.buy_after_selling_net_cost {
                                Some(nb) if nb <= 0 => format!("+{} 남음", format_number(-nb)),
                                Some(nb) => format!("{} 데카", format_number(nb)),
                                None => "-".to_string(),
                            };
                            ui.label(net_buy_str);

                            let (buyable_icon, buyable_label) = if row.can_buy_with_used_owned {
                                ("ok", RichText::new("투입분만 가능").color(theme::MINT))
                            } else if row.can_buy_with_all_owned {
                                ("coin", RichText::new("전량 매각 시 가능").color(theme::BLUE))
                            } else {
                                ("off", RichText::new("불가").color(theme::MUTE))
                            };
                            theme::icon_label(ui, buyable_icon, buyable_label);

                            let (rec_icon, rec_label) = if row.has_missing_prices || row.craft_advantage_over_sell_buy.is_none() {
                                ("wait", RichText::new("시세 미수집/매물없음").color(theme::MUTE))
                            } else {
                                let adv = row.craft_advantage_over_sell_buy.unwrap_or(0);
                                if adv > 0 {
                                    ("hammer", RichText::new(format!("직접 제작 (+{} 데카 유리)", format_number(adv))).color(theme::MINT))
                                } else if adv < 0 {
                                    ("basket_amber", RichText::new(format!("매각·구매 ({} 데카 저렴)", format_number(-adv))).color(theme::BLUE))
                                } else {
                                    ("hold", RichText::new("동일").color(theme::MUTE))
                                }
                            };
                            theme::icon_label(ui, rec_icon, rec_label).on_hover_text(&row.recommendation);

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
                // 오른쪽 8px은 스크롤바 자리
                ui.set_width((ui.available_width() - 8.0).min(CONTENT_MAX_WIDTH));
                ui.add_space(8.0);

                // 1. 상단 타이틀 배너 (실전 스펙업 플래너 특화)
                theme::card()
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.add(theme::icon(ui.ctx(), "star", 28.0));
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("마비노기 모바일 내 관심 장비 찜 & 스펙업 총 견적 플래너")
                                        .font(theme::semibold(18.0))
                                        .color(theme::INK),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "내가 찜해둔 무기, 방어구, 장신구의 실시간 최저가와 {} 가격 범위를 추적하고, 목표 풀세트를 맞추는 데 필요한 총비용(데카) 견적을 실시간으로 산출합니다.",
                                        period_label
                                    ))
                                        .size(12.0)
                                        .color(theme::MUTE),
                                );
                            });
                        });
                    });

                ui.add_space(10.0);

                let fav_items = self.get_group_items(ItemGroup::Favorites);

                // 찜한 품목이 없는 경우 (Empty State 안내 박스)
                if fav_items.is_empty() {
                    egui::Frame::none()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(1.0_f32, theme::LINE))
                        .rounding(12.0)
                        .inner_margin(24.0)
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add(theme::icon(ui.ctx(), "star", 44.0));
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("아직 찜한 장비나 아이템이 없습니다!")
                                        .size(18.0)
                                        .strong()
                                        .color(theme::GOLD),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("1번째 [주요 아이템 시세] 탭이나 [내 직업 장비] 목록에서 내가 맞추고 싶은 무기, 방어구, 장신구 옆의 별 버튼을 눌러보세요.")
                                        .size(13.0)
                                        .color(theme::MUTE),
                                );
                                ui.label(
                                    RichText::new("찜한 장비들의 풀세트 스펙업 총 견적과 최저가 바닥권 도달 여부를 한눈에 계산해 드립니다.")
                                        .size(13.0)
                                        .color(theme::MUTE),
                                );
                                ui.add_space(14.0);
                                if ui.add(theme::primary_button(ui.ctx(), "find", "시세 탭에서 내 직업 장비 둘러보기")).clicked() {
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
                    status_icon: &'static str,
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

                    // 시세 상태 판정 (바닥권 / 최고점 / 적정시세)
                    let (status_icon, status_label, status_color) = if let (Some(cur), Some(min), Some(max)) = (cur_price, min_7d, max_7d) {
                        if cur <= min || cur <= (min as f64 * 1.02) as i64 {
                            ("low", "바닥권 도달 (득템 찬스!)", theme::MINT)
                        } else if cur >= (max as f64 * 0.98) as i64 {
                            ("high", "최근 최고점 (매수 주의)", theme::CORAL)
                        } else {
                            ("hold", "적정 시세 횡보", theme::AMBER)
                        }
                    } else if cur_price.is_some() {
                        ("wait", "데이터 수집 중", theme::MUTE)
                    } else {
                        ("wait", "시세 수집 대기", theme::MUTE)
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
                        status_icon,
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
                    theme::card().show(&mut cols[0], |ui| {
                        ui.set_width(ui.available_width());
                        theme::icon_label(ui, "star", RichText::new("찜한 목표 장비 수").size(12.0).color(theme::GOLD));
                        ui.label(RichText::new(format!("{} 개 품목", total_fav_count)).size(18.0).strong().color(theme::INK));
                        ui.label(RichText::new(format!("* 실시간 시세 반영: {}/{}개 품목", priced_count, total_fav_count)).size(10.0).color(theme::MUTE));
                    });
                    theme::card().show(&mut cols[1], |ui| {
                        ui.set_width(ui.available_width());
                        theme::icon_label(ui, "coin", RichText::new("풀세트 스펙업 총 견적 (현재 최저가)").size(12.0).color(theme::AMBER));
                        ui.label(RichText::new(format!("{} 데카", format_number(total_current_cost))).size(18.0).strong().color(theme::AMBER));
                        ui.label(RichText::new("현재 마켓 최저가로 풀세트 구매 시 총비용").size(10.0).color(theme::MUTE));
                    });
                    theme::card().show(&mut cols[2], |ui| {
                        ui.set_width(ui.available_width());
                        theme::icon_label(ui, "target", RichText::new(format!("{} 최저가 기준 최적 견적", period_label)).size(12.0).color(theme::MINT));
                        ui.label(RichText::new(format!("{} 데카 (-{:.1}%)", format_number(total_optimal_cost), saving_ratio)).size(18.0).strong().color(theme::MINT));
                        ui.label(RichText::new(format!("바닥권 매수 시 약 {} 데카 절약 가능", format_number(saving_potential))).size(10.0).color(theme::MUTE));
                    });
                    theme::card().show(&mut cols[3], |ui| {
                        ui.set_width(ui.available_width());
                        theme::icon_label(ui, "wallet", RichText::new("보유 데카 잔액").size(12.0).color(theme::BLUE));
                        if let Some(deca) = self.deca_balance {
                            ui.label(
                                RichText::new(format!("{} 데카", format_number(deca)))
                                    .size(18.0)
                                    .strong()
                                    .color(theme::BLUE),
                            );
                            let diff = deca - total_current_cost;
                            let (diff_text, diff_color) = if diff >= 0 {
                                (
                                    format!("현재 견적 대비 +{} 데카 여유", format_number(diff)),
                                    theme::MINT,
                                )
                            } else {
                                (
                                    format!("현재 견적 대비 {} 데카 부족", format_number(-diff)),
                                    theme::CORAL,
                                )
                            };
                            ui.label(RichText::new(diff_text).size(10.0).color(diff_color));
                        } else {
                            ui.label(RichText::new("미연동").size(18.0).strong().color(theme::MUTE));
                            ui.label(RichText::new("AI 커넥터 연결 시 자동 조회").size(10.0).color(theme::MUTE));
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let sync_btn_text = if self.is_syncing_game_favorites {
                        "인게임 즐겨찾기 동기화 중..."
                    } else {
                        "인게임 즐겨찾기 동기화"
                    };
                    if ui
                        .add_enabled(
                            !self.is_syncing_game_favorites,
                            theme::icon_button(ui.ctx(), "refresh", sync_btn_text),
                        )
                        .on_hover_text("인게임 마켓 즐겨찾기 목록을 MobiMarket 찜 및 모니터링 목록에 단방향 병합합니다")
                        .clicked()
                    {
                        self.sync_game_favorites();
                    }
                    if let Some(msg) = &self.game_favorites_sync_msg {
                        ui.label(RichText::new(msg).size(11.5).color(theme::BLUE));
                    }
                });

                ui.add_space(10.0);

                // 3. 찜한 장비 정밀 데이터 테이블
                let mut fav_to_toggle: Option<String> = None;
                let mut recipe_to_jump: Option<String> = None;

                theme::card()
                    .show(ui, |ui| {
                        egui::ScrollArea::horizontal().id_salt("specup_fav_grid_scroll").show(ui, |ui| {
                            egui::Grid::new("specup_fav_grid")
                                .striped(true)
                                .min_col_width(70.0)
                                .spacing([22.0, 2.0])
                                .show(ui, |ui| {
                                    // 헤더
                                    ui.label(RichText::new("해제").strong().color(theme::MUTE));
                                    ui.label(RichText::new("품목명").strong().color(theme::MUTE));
                                    ui.label(RichText::new("현재 최저가").strong().color(theme::AMBER));
                                    ui.label(RichText::new(format!("{} 가격 범위", period_label)).strong().color(theme::MUTE));
                                    ui.label(RichText::new("현재 시세 상태").strong().color(theme::INK));
                                    ui.label(RichText::new(format!("{} 최저가 대비 변동", period_label)).strong().color(theme::BLUE));
                                    ui.label(RichText::new("제작 계산").strong().color(theme::GOLD));
                                    ui.end_row();

                                    for row in &rows {
                                        // 1. 찜 해제 버튼
                                        if ui.add(egui::ImageButton::new(theme::icon(ui.ctx(), "star", 17.0)).frame(false))
                                            .on_hover_text("클릭 시 찜 목록에서 해제")
                                            .clicked()
                                        {
                                            fav_to_toggle = Some(row.name.clone());
                                        }

                                        // 2. 품목명
                                        theme::icon_label(ui, theme::item_icon(&row.name), RichText::new(&row.name).font(theme::semibold(13.0)));

                                        // 3. 현재 최저가
                                        let cur_str = if let Some(p) = row.cur_price {
                                            format!("{} 데카", format_number(p))
                                        } else {
                                            "시세없음".to_string()
                                        };
                                        ui.label(RichText::new(cur_str).color(theme::AMBER).strong());

                                        // 4. 최근 7일 가격 범위
                                        let range_str = if let (Some(min), Some(max)) = (row.min_7d, row.max_7d) {
                                            format!("{} ~ {}", format_number(min), format_number(max))
                                        } else {
                                            "-".to_string()
                                        };
                                        ui.label(RichText::new(range_str).color(theme::MUTE));

                                        // 5. 시세 상태
                                        theme::icon_label(ui, row.status_icon, RichText::new(row.status_label).color(row.status_color));

                                        // 6. 7일 최저가 대비 변동
                                        ui.label(RichText::new(&row.diff_min_str).color(theme::BLUE));

                                        // 7. 제작 계산기 바로가기
                                        if row.has_recipe {
                                            if ui.add(theme::icon_button(ui.ctx(), "hammer", "제작비 비교"))
                                                .on_hover_text("2번째 [제작] 탭으로 이동하여 내 인벤토리 재료 차감 실구매액 계산")
                                                .clicked()
                                            {
                                                recipe_to_jump = Some(row.name.clone());
                                            }
                                        } else {
                                            ui.add_enabled(
                                                false,
                                                egui::Button::new(RichText::new("제작 불가").size(10.0).color(theme::DIM)),
                                            ).on_hover_text("제작 레시피가 없는 드롭/상자 전용 완제품입니다");
                                        }

                                        ui.end_row();
                                    }
                                });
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
                // 오른쪽 8px은 스크롤바 자리
                ui.set_width((ui.available_width() - 8.0).min(CONTENT_MAX_WIDTH));
                ui.add_space(8.0);

                // 1. 상단 타이틀 배너
                theme::card()
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.add(theme::icon(ui.ctx(), "coin", 28.0));
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("마비노기 모바일 가공 제작재료 데카벌이 플래너 (2-Track 원가 분석)")
                                        .font(theme::semibold(18.0))
                                        .color(theme::INK),
                                );
                                ui.label(
                                    RichText::new("거래소 판매 수수료 10% 자동 공제(실수령 90%) 기준! 1차 재료 직구매(최소 시간) vs 2차 재료 자체 가공(노력 투자)의 순익과 수수료 적자 함정을 분석합니다.")
                                        .size(12.0)
                                        .color(theme::MUTE),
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
                            .fill(theme::FIELD)
                            .stroke(Stroke::new(1.0_f32, theme::LINE))
                            .rounding(10.0)
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    theme::icon_label(
                                        ui,
                                        "sand",
                                        RichText::new(format!(
                                            "가공 대기열 현황 (수령 가능 {}건):",
                                            works.completed_count
                                        ))
                                        .size(12.0)
                                        .strong()
                                        .color(theme::MINT),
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
                                                    theme::GOLD
                                                } else {
                                                    theme::MUTE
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
                    ui.label(RichText::new("정렬 기준:").strong().color(theme::MUTE));

                    let sort_options = [
                        (MaterialSortMode::Secondary, "crown", "[루트 B] 자체 가공 순익순"),
                        (MaterialSortMode::Primary, "bolt", "[루트 A] 1차 직구매 순익순"),
                        (MaterialSortMode::Hourly, "clock", "시간당 시급순"),
                    ];
                    for (mode, icon, label) in sort_options {
                        if theme::chip(ui, self.material_sort_mode == mode, icon, label).clicked() {
                            self.material_sort_mode = mode;
                            self.material_profit_dirty = true;
                        }
                    }

                    ui.separator();

                    ui.label(RichText::new("생산 수량:").strong().color(theme::MUTE));
                    ui.add(egui::Slider::new(&mut self.material_batch_count, 10..=1000).suffix("개"));
                });

                ui.add_space(10.0);

                // 3. 상단 3대 KPI 카드 (노력 vs 순익 경중 평가)
                let top_secondary = results.iter().max_by_key(|r| r.profit_secondary.unwrap_or(i64::MIN));
                let top_primary = results.iter().filter(|r| !r.is_primary_loss).max_by_key(|r| r.profit_primary.unwrap_or(i64::MIN));
                let loss_count = results.iter().filter(|r| r.is_primary_loss).count();

                let batch_count = self.material_batch_count as i64;

                ui.columns(3, |cols| {
                    theme::card().show(&mut cols[0], |ui| {
                        ui.set_width(ui.available_width());
                        theme::icon_label(ui, "fire", RichText::new("[루트 B] 자체 가공 최고 수익 (노력 투자 1위)").size(12.0).color(theme::AMBER));
                        if let Some(top) = top_secondary {
                            let sec_profit = top.profit_secondary.unwrap_or(0);
                            ui.label(RichText::new(format!("{} (+{} 데카/1회)", top.name, format_number(sec_profit))).size(16.0).strong().color(theme::MINT));
                            let sec_name = top.secondary_ing_name.unwrap_or("-");
                            ui.label(RichText::new(format!("2차 재료 [{}] 자체 가공 시 극대화", sec_name)).size(10.5).color(theme::MUTE));
                        } else {
                            ui.label(RichText::new("시세 분석 중").size(16.0).color(theme::MUTE));
                            ui.label(RichText::new("거래소 데이터 대기").size(10.0).color(theme::DIM));
                        }
                    });

                    theme::card().show(&mut cols[1], |ui| {
                        ui.set_width(ui.available_width());
                        theme::icon_label(ui, "bolt", RichText::new("[루트 A] 1차 직구매 최고 효율 (최소 노력/간편)").size(12.0).color(theme::BLUE));
                        if let Some(top_p) = top_primary {
                            let pri_profit = top_p.profit_primary.unwrap_or(0);
                            ui.label(RichText::new(format!("{} (+{} 데카/1회)", top_p.name, format_number(pri_profit))).size(16.0).strong().color(theme::BLUE));
                            ui.label(RichText::new(format!("재료 [{}] 즉시 매입 가공 가능", top_p.primary_ing_name)).size(10.5).color(theme::MUTE));
                        } else {
                            ui.label(RichText::new("직구매 흑자 품목 없음").size(16.0).color(theme::MUTE));
                            ui.label(RichText::new("모든 완제품 직구매 손해").size(10.0).color(theme::DIM));
                        }
                    });

                    theme::card().show(&mut cols[2], |ui| {
                        ui.set_width(ui.available_width());
                        theme::icon_label(ui, "warn", RichText::new("직구매 적자 주의 품목").size(12.0).color(theme::AMBER));
                        ui.label(RichText::new(format!("{}개 품목", loss_count)).size(16.0).strong().color(theme::AMBER));
                        ui.label(RichText::new("1차 재료 직구매 시 수수료로 손해 (자체 가공 필수!)").size(10.5).color(theme::MUTE));
                    });
                });

                ui.add_space(10.0);

                // 4. 단일 종합 가공 데카벌이 분석 그리드
                let mut newly_selected = None;
                let mut item_to_toggle_fav_from_material: Option<String> = None;

                theme::card()
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::horizontal().id_salt("material_profit_grid_unified_scroll").show(ui, |ui| {
                            egui::Grid::new("material_profit_grid_unified")
                                .striped(true)
                                .min_col_width(70.0)
                                .spacing([22.0, 2.0])
                                .show(ui, |ui| {
                                    // 헤더
                                    ui.label(RichText::new("찜 / 품목명 (클릭 상세)").strong().color(theme::MUTE));
                                    ui.label(RichText::new("산출량").strong().color(theme::MUTE));
                                    ui.label(RichText::new("거래소 판매가").strong().color(theme::AMBER));
                                    ui.label(RichText::new("실수령액 (90%)").strong().color(theme::MINT));
                                    theme::icon_label(ui, "bolt", RichText::new("[루트 A] 1차 직구매 순익").strong().color(theme::BLUE));
                                    theme::icon_label(ui, "fire", RichText::new("[루트 B] 2차 자체 가공 순익").color(theme::AMBER));
                                    ui.label(RichText::new(format!("목표 {}개 자체 순익", batch_count)).strong().color(theme::INK));
                                    ui.label(RichText::new("추천 제작 전략").strong().color(theme::INK));
                                    ui.end_row();

                                    for row in &results {
                                        let is_selected = self.selected_material_name.as_deref() == Some(&row.name);
                                        let is_fav = self.is_favorite(&row.name);

                                        // 1. 찜 토글 & 품목명
                                        ui.horizontal(|ui| {
                                            let fav_icon = if is_fav { "star" } else { "star_off" };
                                            if ui.add(egui::ImageButton::new(theme::icon(ui.ctx(), fav_icon, 17.0)).frame(false))
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(if is_fav { "찜 해제" } else { "찜 목록에 추가 (자동 모니터링)" })
                                                .clicked()
                                            {
                                                item_to_toggle_fav_from_material = Some(row.name.clone());
                                            }

                                            ui.add(theme::icon(ui.ctx(), theme::item_icon(&row.name), 18.0));
                                            if ui.selectable_label(is_selected, &row.name).clicked() {
                                                newly_selected = Some(row.name.clone());
                                            }
                                        });

                                        // 2. 산출량
                                        ui.label(RichText::new(format!("{}개", row.produced_per_craft)).color(theme::MUTE));

                                        // 3. 거래소 판매가
                                        let market_str = if let Some(p) = row.market_price {
                                            format!("{} 데카", format_number(p))
                                        } else {
                                            "시세없음".to_string()
                                        };
                                        ui.label(RichText::new(market_str).color(theme::AMBER).strong());

                                        // 4. 실수령액 (90%)
                                        let rev_str = if let Some(rev) = row.revenue_net {
                                            format!("{} 데카", format_number(rev))
                                        } else {
                                            "-".to_string()
                                        };
                                        ui.label(RichText::new(rev_str).color(theme::MINT));

                                        // 5. [루트 A] 1차 직구매 순익 (툴팁: 1차 재료비)
                                        let (pri_str, pri_color, pri_tip) = if let Some(net1) = row.profit_primary {
                                            let c_str = format_signed_number(net1);
                                            let color = if net1 > 0 {
                                                theme::MINT
                                            } else {
                                                theme::CORAL
                                            };
                                            let tip = format!("• 1차 원재료: {} x {}개 (투입비용: {} 데카)\n• 실수령액: {} 데카\n• 순마진: {} 데카",
                                                row.primary_ing_name, row.primary_ing_qty, format_number(row.primary_cost.unwrap_or(0)),
                                                format_number(row.revenue_net.unwrap_or(0)), format_signed_number(net1));
                                            (c_str, color, tip)
                                        } else {
                                            ("-".to_string(), theme::MUTE, "시세 미수집".to_string())
                                        };
                                        ui.label(RichText::new(pri_str).strong().color(pri_color))
                                            .on_hover_text(pri_tip);

                                        // 6. [루트 B] 2차 자체 가공 순익 (툴팁: 2차 재료비 및 가공 단계)
                                        let (sec_str, sec_color, sec_tip) = if let Some(net2) = row.profit_secondary {
                                            let c_str = format_signed_number(net2);
                                            let color = if net2 >= 70 {
                                                theme::GOLD
                                            } else if net2 > 0 {
                                                theme::MINT
                                            } else {
                                                theme::CORAL
                                            };
                                            let sec_name = row.secondary_ing_name.unwrap_or("-");
                                            let tip = format!("• 2차 하위재료: [{}] 자체 가공 단계 거침\n• 환산 투입원가: {} 데카\n• 2회 연속 가공 순마진: {} 데카",
                                                sec_name, format_number(row.secondary_cost.unwrap_or(0)), format_signed_number(net2));
                                            (c_str, color, tip)
                                        } else {
                                            ("- (단일 단계)".to_string(), theme::MUTE, "2차 가공 단계 없음 (단일 단계 가공품)".to_string())
                                        };
                                        ui.label(RichText::new(sec_str).strong().color(sec_color))
                                            .on_hover_text(sec_tip);

                                        // 7. 목표 N개 자체 순익
                                        let best_profit = row.profit_secondary.or(row.profit_primary);
                                        if let Some(p) = best_profit {
                                            let total_batch_net = (p as f64 * (batch_count as f64 / row.produced_per_craft.max(1) as f64)).round() as i64;
                                            let b_color = if total_batch_net > 0 { theme::INK } else { theme::CORAL };
                                            ui.label(RichText::new(format!("{} 데카", format_number(total_batch_net))).color(b_color));
                                        } else {
                                            ui.label("-");
                                        }

                                        // 8. 추천 제작 전략 뱃지
                                        let (badge_icon, badge_color) = match row.strategy_code {
                                            3 => ("fire", theme::GOLD),
                                            2 => ("bolt", theme::MINT),
                                            1 => ("warn", theme::CORAL),
                                            _ => ("wait", theme::MUTE),
                                        };
                                        theme::icon_label(ui, badge_icon, RichText::new(row.strategy_label).color(badge_color));

                                        ui.end_row();
                                    }
                                });
                        });
                    });

                if let Some(sel) = newly_selected {
                    self.selected_material_name = Some(sel);
                }

                ui.add_space(14.0);

                // 5. 하단 원가 상세 분해 & 스마트 가이드 패널 (선택된 품목)
                if let Some(selected_name) = &self.selected_material_name {
                    if let Some(sel_row) = results.iter().find(|r| &r.name == selected_name) {
                        theme::card()
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.add(theme::icon(ui.ctx(), theme::item_icon(&sel_row.name), 22.0));
                                    ui.label(RichText::new(format!("[{}] 1회 생산 원가 상세 분해 & 스마트 추천 가이드", sel_row.name)).font(theme::semibold(17.0)).color(theme::INK));
                                    ui.label(RichText::new(format!("(1회 {}개 산출 | 완제품 판매가: {} 데카 | 실수령: {} 데카)",
                                        sel_row.produced_per_craft,
                                        sel_row.market_price.map_or("-".to_string(), format_number),
                                        sel_row.revenue_net.map_or("-".to_string(), format_number)
                                    )).size(12.0).color(theme::MUTE));

                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let is_fav = self.is_favorite(&sel_row.name);
                                        let (btn_icon, btn_text) = if is_fav {
                                            ("star", "관심 품목 찜 해제")
                                        } else {
                                            ("star_off", "관심 품목 찜하기")
                                        };
                                        if ui.add(theme::icon_button(ui.ctx(), btn_icon, btn_text)).on_hover_text("1번째 탭 찜 목록 및 3번째 탭 견적 플래너에 즉시 등록합니다.").clicked() {
                                            item_to_toggle_fav_from_material = Some(sel_row.name.clone());
                                        }
                                    });
                                });

                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(8.0);

                                ui.columns(2, |cols| {
                                    // 좌측: 루트 A (1차 직구매)
                                    theme::card().show(&mut cols[0], |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            theme::icon_label(ui, "bolt", RichText::new("[루트 A] 1차 원재료 직구매 제작").strong().color(theme::BLUE));
                                            ui.label(RichText::new("(최소 시간/간편 제작)").size(11.0).color(theme::MUTE));
                                        });
                                        ui.add_space(4.0);

                                        let p_cost = sel_row.primary_cost.map_or("-".to_string(), format_number);
                                        let p_net = sel_row.profit_primary.map_or("-".to_string(), format_signed_number);
                                        let p_hourly = sel_row.hourly_primary.map_or("-".to_string(), format_signed_number);
                                        let color = if sel_row.profit_primary.unwrap_or(0) > 0 { theme::MINT } else { theme::CORAL };

                                        ui.label(format!("• 투입 원재료: {} x {}개", sel_row.primary_ing_name, sel_row.primary_ing_qty));
                                        ui.label(format!("• 1차 직구매 총비용: {} 데카", p_cost));
                                        ui.label(RichText::new(format!("• 1회 순마진: {} 데카", p_net)).strong().color(color));
                                        ui.label(RichText::new(format!("• 시간당 시급: {} 데카/h (소요시간: {}초)", p_hourly, sel_row.duration_secs)).color(theme::MUTE));
                                    });

                                    // 우측: 루트 B (2차 자체 가공)
                                    theme::card().show(&mut cols[1], |ui| {
                                        ui.set_width(ui.available_width());
                                        let sec_total_dur = sel_row.secondary_duration_secs.unwrap_or(sel_row.duration_secs.saturating_mul(2));
                                        ui.horizontal(|ui| {
                                            theme::icon_label(ui, "fire", RichText::new("[루트 B] 2차 원재료 자체 가공 제작").font(theme::semibold(13.0)).color(theme::AMBER));
                                            ui.label(RichText::new(format!("(총 {}초 소요)", sec_total_dur)).size(11.0).color(theme::MUTE));
                                        });
                                        ui.add_space(4.0);

                                        if let Some(sec_name) = sel_row.secondary_ing_name {
                                            let s_cost = sel_row.secondary_cost.map_or("-".to_string(), format_number);
                                            let s_net = sel_row.profit_secondary.map_or("-".to_string(), format_signed_number);
                                            let s_hourly = sel_row.hourly_secondary.map_or("-".to_string(), format_signed_number);
                                            let sec_val = sel_row.profit_secondary.unwrap_or(0);
                                            let s_color = if sec_val >= 70 {
                                                theme::GOLD
                                            } else if sec_val > 0 {
                                                theme::MINT
                                            } else {
                                                theme::CORAL
                                            };

                                            ui.label(format!("• 2차 하위재료: [{}] 자체 가공 단계 거침", sec_name));
                                            ui.label(format!("• 환산 투입원가: {} 데카", s_cost));
                                            ui.label(RichText::new(format!("• 2회 연속 순마진: {} 데카", s_net)).strong().color(s_color));
                                            ui.label(RichText::new(format!("• 시간당 시급: {} 데카/h (총 소요시간: {}초)", s_hourly, sec_total_dur)).color(theme::MUTE));
                                        } else {
                                            ui.label("• 2차 하위 가공 단계가 없는 단일 단계 가공품입니다.");
                                            ui.label("• 1차 원재료를 직구매하여 즉시 가공하는 [루트 A]를 이용하십시오.");
                                            ui.label(RichText::new("• 단일 가공만으로도 안정적인 마진 확보 가능").color(theme::MINT));
                                        }
                                    });
                                });

                                ui.add_space(8.0);

                                // 하단 스마트 인사이트 배너
                                egui::Frame::none()
                                    .fill(theme::FIELD)
                                    .stroke(Stroke::new(1.0_f32, theme::LINE))
                                    .rounding(10.0)
                                    .inner_margin(10.0)
                                    .show(ui, |ui| {
                                        if sel_row.is_primary_loss {
                                            if let Some(p2) = sel_row.profit_secondary {
                                                if p2 > 0 {
                                                    let saved = p2 - sel_row.profit_primary.unwrap_or(0);
                                                    insight(ui, "warn", RichText::new(format!("[직구매 적자 경고]: [{}]은 1차 재료를 거래소에서 바로 사서 제작하면 10% 판매 수수료 때문에 1회당 {} 데카의 손해가 발생합니다! 반드시 2차 재료 [{}]부터 자체 가공하십시오. (1회당 +{} 데카 흑자 반전)",
                                                        sel_row.name,
                                                        sel_row.profit_primary.map_or(0, |n| -n),
                                                        sel_row.secondary_ing_name.unwrap_or("하위재료"),
                                                        format_number(saved)
                                                    )).color(theme::CORAL).strong());
                                                } else {
                                                    insight(ui, "warn", RichText::new(format!("[전 구간 적자 경고]: [{}]은 현재 시세 기준 1차 직구매({} 데카)와 2차 자체 가공({} 데카) 모두 판매 수수료 10% 차감 후 손해가 발생합니다. 시세 회복 시 제작을 권장합니다.",
                                                        sel_row.name,
                                                        sel_row.profit_primary.map_or_else(|| "-".to_string(), format_signed_number),
                                                        format_signed_number(p2)
                                                    )).color(theme::CORAL).strong());
                                                }
                                            } else {
                                                insight(ui, "warn", RichText::new(format!("[직구매 적자 경고]: [{}]은 현재 시세 기준 1차 재료를 매입해 제작하면 판매 수수료 10% 차감 후 1회당 {} 데카 손해가 발생합니다.",
                                                    sel_row.name,
                                                    sel_row.profit_primary.map_or(0, |n| -n)
                                                )).color(theme::CORAL).strong());
                                            }
                                        } else if let (Some(p1), Some(p2)) = (sel_row.profit_primary, sel_row.profit_secondary) {
                                            let saved = p2 - p1;
                                            insight(ui, "bulb", RichText::new(format!("[노력 대비 추천]: 2차 재료 [{}]부터 직접 가공하면 1회당 {} 데카가 더 절약되어 순이익이 크게 증가합니다! 시간 여유가 있을 때는 자체 가공을, 빠른 회전이 필요할 때는 직구매를 추천합니다.",
                                                sel_row.secondary_ing_name.unwrap_or("하위재료"),
                                                format_number(saved)
                                            )).color(theme::MINT).strong());
                                        } else {
                                            insight(ui, "bulb", RichText::new("[간편 제작 추천]: 1차 재료를 거래소에서 바로 매입하여 가공해도 안정적인 수익이 보장되는 품목입니다.").color(theme::BLUE).strong());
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

/// 등락률 글자와 색. 오름은 빨강, 내림은 파랑
fn change_text(change: f64) -> (String, Color32) {
    let (arrow, color) = match change {
        c if c >= 0.05 => ("▲", theme::CORAL),
        c if c <= -0.05 => ("▼", theme::BLUE),
        _ => ("", theme::MUTE),
    };
    (format!("{arrow}{:.1}%", change.abs()), color)
}

/// 전광판 왼쪽에 고정되는 지수
fn ticker(ui: &mut egui::Ui, icon: &str, name: &str, change: f64) -> egui::Response {
    let (change, color) = change_text(change);
    let font = theme::semibold(15.0);
    let name = ui.painter().layout_no_wrap(name.to_string(), font.clone(), theme::INK);
    let change = ui.painter().layout_no_wrap(change, font, color);
    let width = 22.0 + name.size().x + 6.0 + change.size().x;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, TICKER_HEIGHT), egui::Sense::click());
    paint_icon_and_texts(ui, ui.painter(), rect.left_center(), icon, [name, change]);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

const TICKER_HEIGHT: f32 = 24.0;

fn paint_icon_and_texts(
    ui: &egui::Ui,
    painter: &egui::Painter,
    left_center: egui::Pos2,
    icon: &str,
    texts: [std::sync::Arc<egui::Galley>; 2],
) {
    let (mut x, y) = (left_center.x, left_center.y);
    let icon_rect = egui::Rect::from_center_size(egui::pos2(x + 9.0, y), egui::vec2(17.0, 17.0));
    // paint_at은 ui의 자르기 영역만 따르므로, 흐르는 줄에서는 자른 ui를 넘긴다
    theme::icon(ui.ctx(), icon, 17.0).paint_at(ui, icon_rect);
    x += 22.0;
    for galley in texts {
        let size = galley.size();
        painter.galley(egui::pos2(x, y - size.y / 2.0), galley, theme::INK);
        x += size.x + 6.0;
    }
}

/// 흐르는 전광판의 한 칸
struct TickerCell<'a> {
    /// 이 칸 앞에 붙는 구분 제목 (아이콘, 글자, 색)
    heading: Option<(&'static str, &'static str, Color32)>,
    icon: &'a str,
    name: &'a str,
    change: f64,
}

impl<'a> TickerCell<'a> {
    fn new(icon: &'a str, name: &'a str, change: f64) -> Self {
        Self { heading: None, icon, name, change }
    }
}

/// 주식 전광판처럼 오른쪽에서 왼쪽으로 흐르는 한 줄. 마우스를 올리면 멈추고, 누른 칸의 번호를 돌려준다
fn marquee(ui: &mut egui::Ui, id: &str, cells: &[TickerCell], offset: &mut f32) -> Option<usize> {
    const SPEED: f32 = 20.0; // 초당 픽셀
    const GAP: f32 = 30.0;
    /// 한 번에 1픽셀씩 움직이는 간격 (초당 20번). 더 자주 그리면 CPU 부담만 는다
    const FRAME: std::time::Duration = std::time::Duration::from_millis(50);

    let (rect, strip) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), TICKER_HEIGHT), egui::Sense::hover());
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    let painter = ui.painter().clone();

    let font = egui::FontId::proportional(13.0);
    let laid_out: Vec<_> = cells
        .iter()
        .map(|cell| {
            let heading = cell
                .heading
                .map(|(icon, text, color)| (icon, painter.layout_no_wrap(text.to_string(), theme::semibold(13.0), color)));
            let (change, color) = change_text(cell.change);
            let name = painter.layout_no_wrap(cell.name.to_string(), font.clone(), theme::INK);
            let change = painter.layout_no_wrap(change, font.clone(), color);
            let heading_w = heading.as_ref().map_or(0.0, |(_, text)| 22.0 + text.size().x + 14.0);
            let body_w = 22.0 + name.size().x + 6.0 + change.size().x;
            (heading, heading_w, name, change, body_w)
        })
        .collect();
    let content: f32 = laid_out.iter().map(|(_, heading_w, _, _, body_w)| heading_w + body_w + GAP).sum();
    if cells.is_empty() {
        return None;
    }

    if strip.contains_pointer() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    } else {
        *offset += SPEED * ui.input(|i| i.unstable_dt).min(0.1);
        ui.ctx().request_repaint_after(FRAME);
    }
    *offset %= content;

    let mut clicked = None;
    // 빈 곳이 생기지 않게 줄이 찰 때까지 이어 붙인다
    let copies = (rect.width() / content).ceil() as usize + 1;
    for copy in 0..copies {
        let mut x = rect.left() - *offset + copy as f32 * content;
        for (i, (heading, heading_w, name, change, body_w)) in laid_out.iter().enumerate() {
            let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(heading_w + body_w, TICKER_HEIGHT));
            x += heading_w + body_w + GAP;
            if !cell.intersects(rect) {
                continue;
            }
            if let Some((icon, text)) = heading {
                theme::icon(ui.ctx(), icon, 15.0).paint_at(
                    &ui,
                    egui::Rect::from_center_size(cell.left_center() + egui::vec2(9.0, 0.0), egui::vec2(15.0, 15.0)),
                );
                let at = cell.left_center() + egui::vec2(22.0, -text.size().y / 2.0);
                painter.galley(at, text.clone(), theme::INK);
            }
            let body = cell.with_min_x(cell.left() + heading_w);
            let resp = ui
                .interact(body.intersect(rect), ui.id().with((copy, i)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                painter.rect_filled(body.expand2(egui::vec2(5.0, 0.0)), 8.0, theme::FIELD);
            }
            paint_icon_and_texts(&ui, &painter, body.left_center(), cells[i].icon, [name.clone(), change.clone()]);
            if resp.clicked() {
                clicked = Some(i);
            }
        }
    }
    clicked
}

/// 기준 시각의 가격과 지금 가격. 기준 시각 전이나 뒤에 기록이 없으면 비교할 수 없어 None (cutoff가 없으면 첫 기록 기준)
fn price_change(snaps: &[SnapshotRecord], cutoff: Option<&str>) -> Option<(i64, i64)> {
    let from = match cutoff {
        Some(cutoff) => {
            let before = snaps.partition_point(|s| s.scraped_at.as_str() <= cutoff);
            if before == snaps.len() {
                return None; // 기간 안에 새 기록이 없으면 변동을 알 수 없다 (0%로 세면 지수가 100으로 쏠린다)
            }
            &snaps[before.checked_sub(1)?]
        }
        None => snaps.first()?,
    };
    let (from, to) = (from.min_unit_price, snaps.last()?.min_unit_price);
    (from > 0 && to > 0).then_some((from, to))
}

/// 기준 가격을 100으로 본 지수. 비싼 품목에 끌려가지 않도록 등락 비율의 기하평균을 쓴다
fn price_index(changes: impl Iterator<Item = (i64, i64)>) -> Option<f64> {
    let (sum, count) = changes.fold((0.0, 0u32), |(sum, count), (from, to)| {
        (sum + (to as f64 / from as f64).ln(), count + 1)
    });
    (count > 0).then(|| (sum / f64::from(count)).exp() * 100.0)
}

/// 최저가가 바뀐 시점만 최신순으로 추린다 (같은 가격이 이어지면 처음 나온 기록만 남김)
fn price_changes(snaps: &[SnapshotRecord]) -> Vec<&SnapshotRecord> {
    let mut changes: Vec<&SnapshotRecord> = Vec::new();
    for s in snaps {
        if changes.last().is_none_or(|p| (p.min_unit_price, p.in_stock) != (s.min_unit_price, s.in_stock)) {
            changes.push(s);
        }
    }
    changes.reverse();
    changes
}

/// 날짜 글자(약 60px)가 겹치지 않는 가장 촘촘한 시간 눈금 간격(초)
fn time_step((min, max): (f64, f64), width: f32) -> f64 {
    let min_step = (max - min) / (width as f64 / 60.0).max(1.0);
    [1.0, 2.0, 3.0, 6.0, 12.0, 24.0, 48.0, 120.0, 240.0, 720.0]
        .into_iter()
        .map(|hours| hours * 3600.0)
        .find(|step| *step >= min_step)
        .unwrap_or_else(|| (min_step / DAY_SECS).ceil() * DAY_SECS)
}

/// 세로로 약 34px마다 하나씩, 1·2·5 단위로 떨어지는 가격 눈금 간격
fn price_step((min, max): (f64, f64), height: f32) -> f64 {
    let min_step = ((max - min) / (height as f64 / 34.0).max(1.0)).max(1.0);
    let unit = 10_f64.powf(min_step.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * unit)
        .find(|step| *step >= min_step)
        .unwrap_or(unit * 10.0)
}

fn grid_marks((min, max): (f64, f64), step: f64) -> Vec<egui_plot::GridMark> {
    if !(min.is_finite() && max.is_finite() && step.is_finite()) || min > max || (max - min) / step > 500.0 {
        return Vec::new();
    }
    ((min / step).ceil() as i64..=(max / step).floor() as i64)
        .map(|i| egui_plot::GridMark { value: i as f64 * step, step_size: step })
        .collect()
}

fn format_plot_time(secs: f64, format: &str) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|t| t.format(format).to_string())
        .unwrap_or_default()
}

/// 아이콘이 앞에 붙는 여러 줄 안내문
fn insight(ui: &mut egui::Ui, icon: &str, text: RichText) {
    ui.horizontal_top(|ui| {
        ui.add(theme::icon(ui.ctx(), icon, 18.0));
        ui.add(egui::Label::new(text).wrap());
    });
}

/// 시세 목록 열 X좌표 계산: (현재가, 기간최저, 기간최고, 삭제버튼 좌측). 앞의 셋은 오른쪽 끝 기준
fn compute_market_columns(base_x: f32, table_w: f32, has_delete: bool) -> (f32, f32, f32, f32, f32) {
    const STEP: f32 = 77.0;
    let del_left = base_x + table_w - 36.0;
    let col_qty = if has_delete { del_left - 8.0 } else { base_x + table_w - 8.0 };
    (col_qty - 3.0 * STEP, col_qty - 2.0 * STEP, col_qty - STEP, col_qty, del_left)
}

/// 매물수량이 많은 순. 수량을 모르는 품목은 원래 순서대로 뒤에 둔다
fn sort_by_quantity(items: &mut [String], quantities: &HashMap<String, i64>) {
    items.sort_by_key(|name| std::cmp::Reverse(quantities.get(strip_zz_suffix(name)).copied()));
}

/// start 이후 end 전까지 마지막으로 확인한 매물수량
fn quantity_between(records: &[(String, i64)], start: &str, end: Option<&str>) -> Option<i64> {
    records
        .iter()
        .rev()
        .find(|(at, _)| at.as_str() >= start && end.is_none_or(|end| at.as_str() < end))
        .map(|(_, quantity)| *quantity)
}

/// 서버 자료를 받아 합친 뒤 올릴 자료를 준비한다. 서버와 이 PC의 시세가 모두 30분 넘게 지났으면 먼저 한 번 수집한다
async fn sync_with_server(
    db: &Database,
    is_owner: bool,
    collector: Option<Collector>,
    progress: impl Fn(&str),
) -> Result<AppAsyncEvent, String> {
    use crate::store::shared_sync;
    const FRESH: chrono::Duration = chrono::Duration::minutes(30);
    let db_error = |e| format!("DB 처리 실패: {e}");

    let url = crate::config::get_shared_market_url();
    // 다른 주소를 쓰도록 설정했으면 기본 저장소에는 올리지 않는다
    let can_upload = is_owner && url == crate::config::SHARED_MARKET_URL && shared_sync::can_upload().await;
    let (json, sha) = if can_upload {
        let file = shared_sync::fetch_server_file().await?;
        (file.json, Some(file.sha))
    } else {
        (shared_sync::fetch_shared_market_json(&url).await?, None)
    };
    let (recipes_added, snapshots_added) = db.merge_shared_json(&json).await.map_err(db_error)?;
    let quantities_added = db.merge_quantities_json(&json).await.map_err(db_error)?;

    let mut note = String::new();
    if is_owner && !can_upload {
        note = "GitHub 권한을 확인하지 못해 받기만 했습니다.".to_string();
    }
    let mut upload = None;
    if let Some(sha) = sha {
        let now = chrono::Local::now();
        let stale_before = (now - FRESH).format("%Y-%m-%d %H:%M:%S").to_string();
        let last = db.get_last_collection().await.map_err(db_error)?;
        let local_stale = last.is_none_or(|secs| now.timestamp() - secs > FRESH.num_seconds());
        if let Some(collector) = collector.filter(|_| local_stale && !json_is_fresh(&json, &stale_before)) {
            progress("이 PC의 시세도 30분이 지나 새로 수집하는 중...");
            let epoch = collector.collection_epoch.load(Ordering::Acquire);
            collector.request_immediate_run();
            // 게임이 끊기면 끝나지 않으므로 1분까지만 기다리고 있는 자료로 진행한다
            for _ in 0..60 {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                if collector.collection_epoch.load(Ordering::Acquire) != epoch {
                    break;
                }
            }
        }
        upload = db.build_shared_upload(&json, &stale_before).await.map_err(db_error)?.map(|u| (u, sha));
        note = if upload.is_some() {
            "서버 기록이 30분 넘게 지났거나 빠진 자료가 있습니다.".to_string()
        } else {
            "서버 자료가 최신이라 올릴 것이 없습니다.".to_string()
        };
    }
    Ok(AppAsyncEvent::SharedMarketSynced { recipes_added, snapshots_added, quantities_added, note, upload, error: None })
}

/// 공유 자료에 `stale_before` 이후 시세가 있는지
fn json_is_fresh(json: &str, stale_before: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct Snapshots {
        snapshots: Vec<serde_json::Value>,
    }
    serde_json::from_str::<Snapshots>(json)
        .is_ok_and(|s| s.snapshots.iter().any(|row| row[6].as_str().is_some_and(|at| at >= stale_before)))
}

/// 조회한 호가에서 매물수량을 로컬 DB와 화면에 남긴다
async fn record_quantity(
    db: &Database,
    tx: &Sender<AppAsyncEvent>,
    item_name: &str,
    detail: &MarketPriceDetail,
) {
    let recorded_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let quantity = detail.listed_quantity();
    if let Err(e) = db.add_quantity(item_name, &recorded_at, quantity).await {
        tracing::warn!("매물수량 저장 실패: {}", e);
    }
    let _ = tx.send(AppAsyncEvent::QuantityMeasured {
        item_name: item_name.to_string(),
        recorded_at,
        quantity,
    });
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
    fn price_changes_keeps_first_record_of_each_run_newest_first() {
        let snap = |id: i64, price: i64| SnapshotRecord {
            id,
            item_name: "백금강괴".to_string(),
            rarity: None,
            star: None,
            season: None,
            min_unit_price: price,
            in_stock: true,
            scraped_at: String::new(),
        };
        let snaps = [snap(1, 100), snap(2, 100), snap(3, 120), snap(4, 120), snap(5, 100)];
        let ids: Vec<i64> = price_changes(&snaps).iter().map(|s| s.id).collect();
        assert_eq!(ids, [5, 3, 1]);
        assert!(price_changes(&[]).is_empty());
    }

    #[test]
    fn quantity_sort_and_history_lookup() {
        let mut items: Vec<String> = ["모름1", "적음", "많음ZZ", "모름2"].map(String::from).to_vec();
        let quantities = HashMap::from([("적음".to_string(), 0), ("많음".to_string(), 50)]);
        sort_by_quantity(&mut items, &quantities);
        assert_eq!(items, ["많음ZZ", "적음", "모름1", "모름2"]);

        let records = [("10:00".to_string(), 1), ("11:00".to_string(), 2), ("12:00".to_string(), 3)];
        assert_eq!(quantity_between(&records, "10:00", Some("12:00")), Some(2));
        assert_eq!(quantity_between(&records, "12:00", None), Some(3));
        assert_eq!(quantity_between(&records, "12:30", None), None);
    }

    #[test]
    fn index_compares_price_at_period_start_with_now() {
        let snap = |at: &str, price: i64| SnapshotRecord {
            id: 0,
            item_name: String::new(),
            rarity: None,
            star: None,
            season: None,
            min_unit_price: price,
            in_stock: true,
            scraped_at: at.to_string(),
        };
        let snaps = [snap("01", 100), snap("03", 200), snap("05", 50)];
        assert_eq!(price_change(&snaps, Some("04")), Some((200, 50)), "기준 시각 직전 가격");
        assert_eq!(price_change(&snaps, None), Some((100, 50)));
        assert_eq!(price_change(&snaps, Some("00")), None, "기준 시각 전 기록 없음");
        assert_eq!(price_change(&snaps, Some("99")), None, "기준 시각 뒤 기록 없음");
        assert_eq!(price_change(&[], None), None);

        // 두 배와 절반이 만나면 제자리
        let index = price_index([(100, 200), (1_000, 500)].into_iter()).unwrap();
        assert!((index - 100.0).abs() < 1e-9);
        assert_eq!(price_index(std::iter::empty()), None);
    }

    #[test]
    fn plot_steps_are_round_and_do_not_crowd_labels() {
        let week = (0.0, 7.0 * DAY_SECS);
        assert_eq!(time_step(week, 700.0), DAY_SECS);
        assert_eq!(time_step(week, 300.0), 2.0 * DAY_SECS);
        assert_eq!(time_step((0.0, DAY_SECS), 700.0), 3.0 * 3600.0);
        assert_eq!(price_step((340_000.0, 385_000.0), 200.0), 10_000.0);
        assert_eq!(price_step((40.0, 41.0), 200.0), 1.0, "1데카보다 잘게 나누지 않음");
        let marks: Vec<f64> = grid_marks((15.0, 45.0), 10.0).iter().map(|m| m.value).collect();
        assert_eq!(marks, [20.0, 30.0, 40.0]);
        assert!(grid_marks((45.0, 15.0), 10.0).is_empty(), "겹치지 않는 구간");
        assert!(grid_marks((f64::NEG_INFINITY, f64::INFINITY), 10.0).is_empty());
    }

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
        assert_eq!(CRAFT_GRADES[1..], *crate::config::SERIES_EQUIPMENT_KEYWORDS);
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
