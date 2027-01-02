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

#[tokio::test]
async fn shared_upload_adds_local_records_only_when_server_is_stale() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test.db")).unwrap();
    let server = sample_payload(); // 서버의 마지막 시세: 2026-12-30 10:00:00
    db.merge_shared_json(&server).await.unwrap();
    assert!(db.build_shared_upload(&server, "2026-12-30 11:00:00").await.unwrap().is_none(), "새 기록 없음");

    db.insert_snapshot("백금강괴", None, None, None, 1300, true).await.unwrap();
    db.insert_snapshot("나만 보는 품목", None, None, None, 5, true).await.unwrap();
    db.insert_snapshot("허상의 마력석", None, None, None, 50, true).await.unwrap();
    for name in ["나만 보는 품목", "허상의 마력석"] {
        db.add_monitored_item(name, Some("사용자 추가")).await.unwrap();
    }
    assert!(db.build_shared_upload(&server, "2026-12-30 09:30:00").await.unwrap().is_none(), "서버가 30분 이내");

    let upload = db.build_shared_upload(&server, "2026-12-30 11:00:00").await.unwrap().unwrap();
    assert_eq!(upload.snapshots, 2, "직접 추가한 품목은 빼고, 기본 품목은 올린다");
    assert!(!upload.json.contains("나만 보는 품목"));
    assert!(upload.json.contains("운철괴") && upload.json.contains("테스트 숏소드ZZ"), "서버 기록 유지");

    // 목록에서 빼면 '사용자 추가' 표시가 사라지지만 여전히 올리지 않는다. 함께 수집된 비슷한 이름도 마찬가지다
    db.remove_monitored_item("나만 보는 품목").await.unwrap();
    db.insert_snapshot("나만 보는 품목+", None, None, None, 5, true).await.unwrap();
    let upload = db.build_shared_upload(&server, "2026-12-30 11:00:00").await.unwrap().unwrap();
    assert_eq!(upload.snapshots, 2);
    assert!(!upload.json.contains("나만 보는 품목"));

    // 시세가 최신이어도 서버에 없는 매물수량은 올린다
    db.add_quantity("백금강괴", "2026-12-30 10:10:00", 7).await.unwrap();
    db.add_quantity("나만 보는 품목", "2026-12-30 10:10:00", 7).await.unwrap();
    let upload = db.build_shared_upload(&server, "2026-12-30 09:30:00").await.unwrap().unwrap();
    assert_eq!(upload.quantities, 1);
    // 서버 수량은 그 품목이 30분 넘게 지났을 때만 바꿀 이유가 된다
    db.add_quantity("백금강괴", "2026-12-30 10:50:00", 9).await.unwrap();
    assert!(db.build_shared_upload(&upload.json, "2026-12-30 09:30:00").await.unwrap().is_none());
    assert_eq!(db.build_shared_upload(&upload.json, "2026-12-30 10:20:00").await.unwrap().unwrap().quantities, 1);
    // 올린 자료를 다시 받으면 그대로 들어간다
    let other = Database::new(&dir.path().join("other.db")).unwrap();
    assert_eq!(other.merge_quantities_json(&upload.json).await.unwrap(), 1);
    assert_eq!(other.merge_shared_json(&upload.json).await.unwrap().0, 1);
}

#[tokio::test]
async fn delisted_items_come_back_when_seen_again() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test.db")).unwrap();
    db.update_delisted(vec!["사라진 상자".into(), "세공된 가넷".into()], vec![]).await.unwrap();
    db.update_delisted(vec![], vec!["세공된 가넷".into()]).await.unwrap();
    assert_eq!(db.get_delisted().await.unwrap().into_iter().collect::<Vec<_>>(), ["사라진 상자"]);

    // 마지막 수집보다 새로운 시세를 서버에서 받으면 돌아오고, 예전 시세로는 돌아오지 않는다
    db.set_last_collection(chrono::Local::now().timestamp()).await.unwrap();
    let shared = |at: &str| serde_json::json!({"recipes": [], "snapshots": [["사라진 상자", null, null, null, 10, 1, at]]}).to_string();
    db.merge_shared_json(&shared("2026-01-01 00:00:00")).await.unwrap();
    assert_eq!(db.get_delisted().await.unwrap().len(), 1);
    db.merge_shared_json(&shared("2999-01-01 00:00:00")).await.unwrap();
    assert!(db.get_delisted().await.unwrap().is_empty());
}

#[tokio::test]
async fn bundled_data_reaches_existing_db_once() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test.db")).unwrap();
    db.insert_snapshot("내 기록", None, None, None, 5, true).await.unwrap();
    assert!(db.merge_bundled().await.unwrap().0 > 0, "쓰던 DB에도 새 버전의 시세가 들어간다");
    assert_eq!(db.merge_bundled().await.unwrap(), (0, 0));
    assert!(db.get_all_snapshots_grouped(10).await.unwrap().contains_key("내 기록"));
}
