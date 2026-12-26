use mobi_market::cli::client::encode_cli_body_if_non_ascii;
use mobi_market::cli::models::{
    alter_reason_label, craft_reason_label, find_currency_amount, AlteringWorksResponse, CraftItem,
    CurrencyEntry, FavoriteMarketResponse, GrowthGuideResponse, MarketPriceDetail, MyInfoResponse,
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

#[test]
fn my_info_parses_living_skills_with_optional_exp() {
    let raw = r#"{
        "Title": "궁수",
        "RealmName": "아이라",
        "Level": 100,
        "EnabledCombatJobDisplayName": "궁수",
        "LivingSkills": [
            {"DisplayName": "대장 기술", "Level": 16, "Exp": 2240, "MaxExp": 3175},
            {"DisplayName": "연금술", "Level": 10}
        ]
    }"#;
    let info: MyInfoResponse = serde_json::from_str(raw).unwrap();
    assert_eq!(info.living_skills.len(), 2);
    assert_eq!(info.living_skills[0].display_name, "대장 기술");
    assert_eq!(info.living_skills[0].level, 16);
    assert_eq!(info.living_skills[0].exp, Some(2240));
    assert_eq!(info.living_skills[0].max_exp, Some(3175));
    assert_eq!(info.living_skills[1].exp, None);
    assert_eq!(info.living_skills[1].max_exp, None);
}

#[test]
fn growth_guide_parses_unlocked_and_locked_contents() {
    let raw = r#"{
        "Contents": [
            {
                "Target": "던전",
                "DayType": "Daily",
                "IsUnlocked": true,
                "IsCompleted": false,
                "OwnedAmount": 12
            },
            {
                "Target": "레이드",
                "DayType": "Weekly",
                "IsUnlocked": false,
                "UnlockHint": "레벨 80 달성 시 해금"
            }
        ]
    }"#;
    let guide: GrowthGuideResponse = serde_json::from_str(raw).unwrap();
    assert_eq!(guide.contents.len(), 2);
    assert!(guide.contents[0].is_unlocked);
    assert_eq!(guide.contents[0].owned_amount, Some(12));
    assert!(!guide.contents[1].is_unlocked);
    assert_eq!(
        guide.contents[1].unlock_hint.as_deref(),
        Some("레벨 80 달성 시 해금")
    );
}

#[test]
fn alter_reason_label_handles_queue_full_and_fallback() {
    assert_eq!(alter_reason_label("queue_full"), "가공 대기열 가득 참");
    assert_eq!(alter_reason_label("not_enough_ingredient"), "재료 부족");
    assert_eq!(alter_reason_label("unknown"), "가공 조건 미충족");
}

#[test]
fn encode_cli_body_handles_ascii_korean_and_padding() {
    // ASCII는 원문 유지
    assert_eq!(
        encode_cli_body_if_non_ascii(r#"{"favorites":true}"#),
        r#"{"favorites":true}"#
    );
    // 스킬 문서 예시: "안녕" (6바이트, 패딩 없음)
    assert_eq!(encode_cli_body_if_non_ascii("안녕"), "base64:7JWI64WV");
    // 패딩 '==' (1바이트 추가: "안녕" + "a" = 7바이트)
    assert_eq!(encode_cli_body_if_non_ascii("안녕a"), "base64:7JWI64WVYQ==");
    // 패딩 '=' (2바이트 추가: "안녕" + "ab" = 8바이트)
    assert_eq!(encode_cli_body_if_non_ascii("안녕ab"), "base64:7JWI64WVYWI=");
}
