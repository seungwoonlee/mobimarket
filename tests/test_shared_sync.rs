use mobi_market::store::shared_sync::fetch_shared_market_json;
use mobi_market::store::Database;
use tempfile::tempdir;

fn sample_payload() -> String {
    serde_json::json!({
        "recipes": [
            {
                "display_name": "테스트 숏소드ZZ",
                "produced_per_craft": 1,
                "success_rate": 100.0,
                "critical_success_rate": 10.0,
                "ingredients_json": r#"[{"DisplayName":"백금강괴","Required":2,"Owned":0}]"#
            }
        ],
        "snapshots": [
            ["백금강괴", null, null, null, 1200, 10, "2026-12-30 10:00:00"],
            ["백금강괴", null, null, null, 1200, 10, "2026-12-30 10:00:00"],
            ["운철괴", null, null, null, 800, 5, "2026-12-30 10:00:00"]
        ]
    })
    .to_string()
}

#[tokio::test]
async fn merge_shared_json_inserts_and_deduplicates() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test.db")).unwrap();
    let payload = sample_payload();

    // 1차 병합: 페이로드 내부 중복(백금강괴 동일 시각) 제거되어 스냅샷 2건, 레시피 1건 추가
    let (rec1, snap1) = db.merge_shared_json(&payload).await.unwrap();
    assert_eq!((rec1, snap1), (1, 2));

    // 2차 병합: 이미 존재하는 항목은 모두 건너뜀
    let (rec2, snap2) = db.merge_shared_json(&payload).await.unwrap();
    assert_eq!((rec2, snap2), (0, 0));

    let recipes = db.get_recipes(Some("테스트 숏소드")).await.unwrap();
    assert_eq!(recipes.len(), 1);
    let grouped = db.get_all_snapshots_grouped(10).await.unwrap();
    assert_eq!(grouped.get("백금강괴").unwrap().len(), 1);
    assert_eq!(grouped.get("운철괴").unwrap().len(), 1);
}

#[tokio::test]
async fn merge_shared_json_registers_series_equipment_in_monitored_even_without_snapshots() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test.db")).unwrap();
    let payload = serde_json::json!({
        "recipes": [
            {
                "display_name": "서리의 신규 대검ZZ",
                "produced_per_craft": 1,
                "success_rate": 100.0,
                "critical_success_rate": 0.0,
                "ingredients_json": "[]"
            }
        ],
        "snapshots": []
    })
    .to_string();

    let (rec, snap) = db.merge_shared_json(&payload).await.unwrap();
    assert_eq!((rec, snap), (1, 0));

    let monitored = db.get_monitored_items().await.unwrap();
    assert!(monitored.contains(&"서리의 신규 대검ZZ".to_string()));
}

#[tokio::test]
async fn merge_shared_json_preserves_favorites_and_rejects_bad_json() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test.db")).unwrap();

    db.add_favorite("내 찜 아이템ZZ").await.unwrap();
    let err = db.merge_shared_json("{not-json").await;
    assert!(err.is_err());

    let favs = db.get_all_favorites().await.unwrap();
    assert!(favs.contains("내 찜 아이템ZZ"));
}

#[tokio::test]
async fn fetch_shared_market_json_rejects_non_http_scheme() {
    let err = fetch_shared_market_json("file:///etc/passwd").await;
    assert!(err.is_err());
    assert!(err.unwrap_err().contains("URL 스킴"));
}
