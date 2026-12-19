use mobi_market::cli::models::{
    craft_reason_label, find_currency_amount, AlteringWorksResponse, CraftItem, CurrencyEntry,
    FavoriteMarketResponse, MarketPriceDetail,
};

#[test]
fn craft_item_allows_omitted_critical_success_rate_and_parses_reason() {
    let raw = r#"{
        "DisplayName": "테스트 검",
        "Variant": 2,
        "Craftable": false,
        "ProducedPerCraft": 1,
        "SuccessRate": 70.0,
        "Reason": "insufficient_living_skill_level",
        "Ingredients": []
    }"#;
    let item: CraftItem = serde_json::from_str(raw).expect("CriticalSuccessRate 생략 시 파싱 성공");
    assert_eq!(item.display_name, "테스트 검");
    assert_eq!(item.variant, Some(2));
    assert!(!item.craftable);
    assert_eq!(item.critical_success_rate, 0.0);
    assert_eq!(item.reason_label(), Some("생활 스킬 레벨 부족"));
    assert_eq!(craft_reason_label("unknown_code"), "제작 조건 미충족");
}

#[test]
fn market_price_detail_parses_tiers_and_sold_out() {
    let raw_in_stock = r#"{
        "DisplayName": "마력 깃든 용비늘",
        "Rarity": "전설",
        "MinAskUnitPrice": 352466,
        "MaxAskUnitPrice": 403163,
        "AverageUnitPrice": 347201,
        "PriceTiers": [
            {"UnitPrice": 352466, "Count": 1},
            {"UnitPrice": 352767, "Count": 1},
            {"UnitPrice": 369250, "Count": 2}
        ]
    }"#;
    let detail: MarketPriceDetail = serde_json::from_str(raw_in_stock).unwrap();
    assert_eq!(detail.min_ask_unit_price, Some(352466));
    assert_eq!(detail.average_unit_price, Some(347201));
    assert_eq!(detail.price_tiers.len(), 3);
    assert_eq!(detail.price_tiers[2].count, 2);

    let raw_sold_out = r#"{
        "DisplayName": "희귀 아이템",
        "AverageUnitPrice": 1000
    }"#;
    let sold_out: MarketPriceDetail = serde_json::from_str(raw_sold_out).unwrap();
    assert_eq!(sold_out.min_ask_unit_price, None);
    assert_eq!(sold_out.max_ask_unit_price, None);
    assert!(sold_out.price_tiers.is_empty());
}

#[test]
fn favorite_market_response_parses_empty_and_non_empty_rows() {
    let empty: FavoriteMarketResponse = serde_json::from_str(r#"{"Rows":[]}"#).unwrap();
    assert!(empty.rows.is_empty());

    let non_empty: FavoriteMarketResponse = serde_json::from_str(
        r#"{"Rows":[{"DisplayName":"거미줄","InStock":true,"MinUnitPrice":50}]}"#,
    )
    .unwrap();
    assert_eq!(non_empty.rows.len(), 1);
    assert_eq!(non_empty.rows[0].display_name, "거미줄");
    assert_eq!(non_empty.rows[0].min_unit_price, Some(50));
}

#[test]
fn altering_works_response_parses_camel_and_pascal_fields() {
    let raw = r#"{
        "completedCount": 1,
        "works": [
            {
                "DisplayName": "철괴(광석)",
                "FacilityName": "금속 가공 시설",
                "State": "Completed",
                "IsCompleted": true,
                "RemainingSeconds": 0
            },
            {
                "DisplayName": "상급 목재",
                "FacilityName": "목재 가공 시설",
                "State": "InProgress",
                "IsCompleted": false,
                "RemainingSeconds": 120
            }
        ]
    }"#;
    let res: AlteringWorksResponse = serde_json::from_str(raw).unwrap();
    assert_eq!(res.completed_count, 1);
    assert_eq!(res.works.len(), 2);
    assert!(res.works[0].is_completed);
    assert_eq!(res.works[1].remaining_seconds, 120);
}

#[test]
fn currencies_response_extracts_deca_and_spirit_wings() {
    let raw = r#"[
        {"DisplayName":"M캐시","Amount":180},
        {"DisplayName":"데카","Amount":14738},
        {"DisplayName":"정령의 날개","Amount":97562}
    ]"#;
    let entries: Vec<CurrencyEntry> = serde_json::from_str(raw).unwrap();
    assert_eq!(find_currency_amount(&entries, "데카"), Some(14738));
    assert_eq!(find_currency_amount(&entries, "정령의 날개"), Some(97562));
    assert_eq!(find_currency_amount(&entries, "없는재화"), None);
}
