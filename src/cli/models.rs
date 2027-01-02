use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliStatus {
    pub pipe: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LivingSkillEntry {
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Level")]
    pub level: i64,
    #[serde(rename = "Exp", default)]
    pub exp: Option<i64>,
    #[serde(rename = "MaxExp", default)]
    pub max_exp: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyInfoResponse {
    #[serde(rename = "Title")]
    pub title: Option<String>,
    #[serde(rename = "RealmName")]
    pub realm_name: Option<String>,
    #[serde(rename = "Level")]
    pub level: Option<i64>,
    #[serde(rename = "EnabledCombatJobDisplayName")]
    pub job_name: Option<String>,
    #[serde(rename = "LivingSkills", default)]
    pub living_skills: Vec<LivingSkillEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketPricesResponse {
    #[serde(rename = "Results")]
    pub results: Option<Vec<MarketQueryResult>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketQueryResult {
    #[serde(rename = "Query")]
    pub query: String,
    #[serde(rename = "Matched")]
    pub matched: bool,
    #[serde(rename = "Rows")]
    pub rows: Vec<MarketRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketRow {
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Rarity")]
    pub rarity: Option<String>,
    #[serde(rename = "Star")]
    pub star: Option<i64>,
    #[serde(rename = "Season")]
    pub season: Option<String>,
    #[serde(rename = "MainAttributeRange")]
    pub main_attribute_range: Option<String>,
    #[serde(rename = "Favorite")]
    pub favorite: Option<bool>,
    #[serde(rename = "InStock")]
    pub in_stock: bool,
    #[serde(rename = "MinUnitPrice")]
    pub min_unit_price: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraftableItemsResponse {
    #[serde(rename = "craftingUnlocked")]
    pub crafting_unlocked: bool,
    pub items: Vec<CraftItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraftItem {
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Variant", default)]
    pub variant: Option<i64>,
    #[serde(rename = "Craftable")]
    pub craftable: bool,
    #[serde(rename = "ProducedPerCraft")]
    pub produced_per_craft: i64,
    #[serde(rename = "SuccessRate")]
    pub success_rate: f64,
    /// 시설 미건설 시 CLI에서 생략되므로 default(0.0) 필수
    #[serde(rename = "CriticalSuccessRate", default)]
    pub critical_success_rate: f64,
    #[serde(rename = "Reason", default)]
    pub reason: Option<String>,
    #[serde(rename = "Ingredients")]
    pub ingredients: Vec<CraftIngredient>,
}

impl CraftItem {
    pub fn reason_label(&self) -> Option<&'static str> {
        self.reason.as_deref().map(craft_reason_label)
    }
}

/// CLI 제작 불가 Reason 코드 -> 한글 라벨 변환
pub fn craft_reason_label(reason: &str) -> &'static str {
    match reason {
        "insufficient_living_skill_level" => "생활 스킬 레벨 부족",
        "insufficient_facility_level" => "시설 레벨 부족",
        "insufficient_decor_score" => "데코 점수 부족",
        "not_enough_ingredient" => "재료 부족",
        "ingredient_locked" => "재료 잠금됨",
        "insufficient_transfer_cost" => "이동 비용 부족",
        _ => "제작 조건 미충족",
    }
}

/// CLI 가공 불가 Reason 코드 -> 한글 라벨 변환 (get_alterable_items / execute_altering)
pub fn alter_reason_label(reason: &str) -> &'static str {
    match reason {
        "queue_full" => "가공 대기열 가득 참",
        "insufficient_facility_level" => "시설 레벨 부족",
        "not_enough_ingredient" => "재료 부족",
        "ingredient_locked" => "재료 잠금됨",
        "insufficient_transfer_cost" => "이동 비용 부족",
        _ => "가공 조건 미충족",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraftIngredient {
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Required")]
    pub required: i64,
    #[serde(rename = "Owned")]
    pub owned: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnedItem {
    #[serde(rename = "Location")]
    pub location: String, // "inventory", "character_storage", "account_storage"
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Count")]
    pub count: i64,
    #[serde(rename = "IsLocked", default)]
    pub is_locked: bool,
}

/// get_market_prices ({"favorites": true}) 응답 모델
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoriteMarketResponse {
    #[serde(rename = "Rows", default)]
    pub rows: Vec<MarketRow>,
}

/// get_market_price_detail 호가 단계 (최대 3단계)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PriceTier {
    #[serde(rename = "UnitPrice")]
    pub unit_price: i64,
    #[serde(rename = "Count")]
    pub count: i64,
}

/// get_market_price_detail 응답 모델
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MarketPriceDetail {
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Rarity", default)]
    pub rarity: Option<String>,
    #[serde(rename = "Star", default)]
    pub star: Option<i64>,
    #[serde(rename = "Season", default)]
    pub season: Option<String>,
    #[serde(rename = "MainAttributeRange", default)]
    pub main_attribute_range: Option<String>,
    #[serde(rename = "MinAskUnitPrice", default)]
    pub min_ask_unit_price: Option<i64>,
    #[serde(rename = "MaxAskUnitPrice", default)]
    pub max_ask_unit_price: Option<i64>,
    #[serde(rename = "AverageUnitPrice", default)]
    pub average_unit_price: Option<i64>,
    #[serde(rename = "PriceTiers", default)]
    pub price_tiers: Vec<PriceTier>,
}

impl MarketPriceDetail {
    /// 가장 싼 3단계까지의 매물수량 합계 (그보다 비싼 매물은 CLI가 알려 주지 않는다)
    pub fn listed_quantity(&self) -> i64 {
        self.price_tiers.iter().map(|t| t.count).sum()
    }
}

/// get_altering_works 개별 작업 모델 (내부 필드 PascalCase)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AlteringWork {
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "FacilityName")]
    pub facility_name: String,
    #[serde(rename = "State")]
    pub state: String,
    #[serde(rename = "IsCompleted")]
    pub is_completed: bool,
    #[serde(rename = "RemainingSeconds", default)]
    pub remaining_seconds: i64,
}

/// get_altering_works 응답 모델 (상위 필드 camelCase)
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AlteringWorksResponse {
    #[serde(rename = "completedCount", default)]
    pub completed_count: i64,
    #[serde(rename = "works", default)]
    pub works: Vec<AlteringWork>,
}

/// get_currencies 개별 재화 항목
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CurrencyEntry {
    #[serde(rename = "DisplayName")]
    pub display_name: String,
    #[serde(rename = "Amount")]
    pub amount: i64,
}

/// 재화 목록에서 주요 잔액 추출 (데카, 정령의 날개)
pub fn find_currency_amount(entries: &[CurrencyEntry], target_name: &str) -> Option<i64> {
    entries
        .iter()
        .find(|e| e.display_name == target_name)
        .map(|e| e.amount)
}

/// get_growth_guide 개별 성장 가이드 콘텐츠 항목
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrowthGuideContent {
    #[serde(rename = "Target")]
    pub target: String,
    #[serde(rename = "DayType")]
    pub day_type: String, // "Daily" | "Weekly"
    #[serde(rename = "IsUnlocked", default)]
    pub is_unlocked: bool,
    #[serde(rename = "IsCompleted", default)]
    pub is_completed: Option<bool>,
    #[serde(rename = "RemainingCount", default)]
    pub remaining_count: Option<i64>,
    #[serde(rename = "MaxCount", default)]
    pub max_count: Option<i64>,
    #[serde(rename = "OwnedAmount", default)]
    pub owned_amount: Option<i64>,
    #[serde(rename = "UnlockHint", default)]
    pub unlock_hint: Option<String>,
}

/// get_growth_guide 응답 모델
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct GrowthGuideResponse {
    #[serde(rename = "Contents", default)]
    pub contents: Vec<GrowthGuideContent>,
}
