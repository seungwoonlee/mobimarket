use mobi_market::cli::CliClient;
use mobi_market::collector::Collector;
use mobi_market::store::Database;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::tempdir;

#[tokio::test]
async fn test_collector_skips_when_already_collecting() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test_collector.db")).unwrap();
    let cli = Arc::new(CliClient::new());
    let collector = Collector::new(cli, db, 300);

    // 이미 수집 중인 상태 시뮬레이션
    collector.is_collecting.store(true, Ordering::Release);
    let res = collector.run_once().await;
    assert!(res.is_ok());
    // 중복 실행을 건너뛰었으므로 기존 플래그가 유지됨
    assert!(collector.is_collecting.load(Ordering::Acquire));
}

#[tokio::test]
async fn test_database_batch_snapshots_merge_zz_variants() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test_batch.db")).unwrap();

    db.insert_snapshot("잔영의 숏소드", None, None, None, 1000, true)
        .await
        .unwrap();
    db.insert_snapshot("잔영의 숏소드ZZ", None, None, None, 1200, true)
        .await
        .unwrap();

    let grouped = db.get_all_snapshots_grouped(50).await.unwrap();
    let snaps = grouped.get("잔영의 숏소드").expect("정규화 키 존재 필요");
    assert_eq!(snaps.len(), 2);
    assert_eq!(snaps[0].min_unit_price, 1000);
    assert_eq!(snaps[1].min_unit_price, 1200);

    let history = db.get_snapshot_history("잔영의 숏소드ZZ", 10).await.unwrap();
    assert_eq!(history.len(), 2);
}

#[tokio::test]
async fn test_database_cleans_stale_default_seeds_preserves_user_items() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("test_stale_seeds.db");

    // 1. DB 초기화 후 과거 버전 '기본' 유령 품목과 '사용자 추가' 품목을 직접 삽입 시뮬레이션
    {
        let _db = Database::new(&db_path).unwrap();
    }
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn
        .execute(
            "INSERT INTO monitored_items (item_name, group_name) VALUES ('단단한 무쇠괴', '기본')",
            [],
        )
        .unwrap();
    raw_conn
        .execute(
            "INSERT INTO monitored_items (item_name, group_name) VALUES ('사용자커스텀품목', '사용자 추가')",
            [],
        )
        .unwrap();
    drop(raw_conn);

    // 2. Database::new 재기동 시 폐기된 '기본' 시드는 삭제되고 '사용자 추가'는 보존되어야 함
    let db = Database::new(&db_path).unwrap();
    let items = db.get_monitored_items().await.unwrap();
    assert!(!items.contains(&"단단한 무쇠괴".to_string()));
    assert!(items.contains(&"사용자커스텀품목".to_string()));
}

#[tokio::test]
async fn test_bundled_seed_injection_sanitized_and_idempotent() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test_bundled_seed.db")).unwrap();

    // 1. 최초 빈 DB에 내장 시드 적재
    let (rec_cnt, snap_cnt) = db.seed_bundled_data_if_empty().unwrap();
    assert!(rec_cnt >= 70, "내장 레시피 적재 건수 확인: {}", rec_cnt);
    assert!(snap_cnt >= 8000, "내장 스냅샷 적재 건수 확인: {}", snap_cnt);

    // 2. 개인정보(favorites 및 ingredients 내 Owned 수량) 완전 제거 검증
    let favs = db.get_all_favorites().await.unwrap();
    assert!(favs.is_empty(), "내장 시드에는 개인 찜 목록이 없어야 함");

    let recipes = db.get_recipes(None).await.unwrap();
    assert_eq!(recipes.len(), rec_cnt);
    for rec in &recipes {
        let ings: Vec<mobi_market::cli::CraftIngredient> =
            serde_json::from_str(&rec.ingredients_json).unwrap();
        for ing in ings {
            assert_eq!(
                ing.owned, 0,
                "레시피 {} 재료 {}의 개인 보유량(Owned)이 0이 아님!",
                rec.display_name, ing.display_name
            );
        }
    }

    // 3. 시세 맵 정상 조회 및 2회차 호출 멱등성(0, 0) 검증
    let price_map = db.get_all_latest_price_map().await.unwrap();
    assert!(!price_map.is_empty());
    let (rec_cnt2, snap_cnt2) = db.seed_bundled_data_if_empty().unwrap();
    assert_eq!((rec_cnt2, snap_cnt2), (0, 0));

    // 4. 이미 데이터가 존재하는 DB에는 덮어쓰지 않음 검증
    let db_existing = Database::new(&dir.path().join("test_existing.db")).unwrap();
    db_existing
        .insert_snapshot("커스텀품목", None, None, None, 1234, true)
        .await
        .unwrap();
    let (_, snap_existing) = db_existing.seed_bundled_data_if_empty().unwrap();
    assert_eq!(snap_existing, 0);
}

#[tokio::test]
async fn test_recipes_variant_migration_and_roundtrip() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("test_variant_migration.db");

    // 1. 구버전 스키마(variant 컬럼 없음, user_version=3) 시뮬레이션
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE market_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_name TEXT NOT NULL,
                rarity TEXT,
                star INTEGER,
                season TEXT,
                min_unit_price INTEGER NOT NULL,
                in_stock INTEGER NOT NULL,
                scraped_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );
            CREATE TABLE recipes (
                display_name TEXT PRIMARY KEY,
                produced_per_craft INTEGER NOT NULL DEFAULT 1,
                success_rate REAL DEFAULT 100.0,
                critical_success_rate REAL DEFAULT 0.0,
                ingredients_json TEXT NOT NULL,
                updated_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );
            CREATE TABLE monitored_items (
                item_name TEXT PRIMARY KEY,
                group_name TEXT,
                added_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );
            CREATE TABLE favorites (
                item_name TEXT PRIMARY KEY,
                created_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );
            PRAGMA user_version = 3;
            "#,
        )
        .unwrap();
    }

    // 2. Database::new 실행 시 마이그레이션 v4가 멱등 적용되어야 함
    let db = Database::new(&db_path).unwrap();
    let items = db.get_monitored_items().await.unwrap();
    assert!(items.contains(&"흑철강괴".to_string()));
    assert!(items.contains(&"특급 목재+".to_string()));
    assert!(items.contains(&"특급 가죽+".to_string()));
    assert!(items.contains(&"특급 옷감+".to_string()));
    assert!(items.contains(&"세공된 가넷ZZ".to_string()));

    // 3. variant 포함 배치 저장 및 단건 저장/조회 검증
    db.upsert_recipes_batch(vec![
        (
            "해연의 숏소드ZZ".to_string(),
            Some(1),
            1,
            60.0,
            12.0,
            "[]".to_string(),
        ),
        (
            "잔영의 숏소드ZZ".to_string(),
            None,
            1,
            70.0,
            12.0,
            "[]".to_string(),
        ),
    ])
    .await
    .unwrap();
    db.upsert_recipe_with_variant("혹한의 숏소드ZZ", Some(1), 1, 60.0, 12.0, "[]")
        .await
        .unwrap();

    let all = db.get_recipes(None).await.unwrap();
    let haeyeon = all.iter().find(|r| r.display_name == "해연의 숏소드ZZ").unwrap();
    let janyeong = all.iter().find(|r| r.display_name == "잔영의 숏소드ZZ").unwrap();
    let hokhan = all.iter().find(|r| r.display_name == "혹한의 숏소드ZZ").unwrap();
    assert_eq!(haeyeon.variant, Some(1));
    assert_eq!(janyeong.variant, None);
    assert_eq!(hokhan.variant, Some(1));

    let filtered = db.get_recipes(Some("혹한")).await.unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].variant, Some(1));
}
