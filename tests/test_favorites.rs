use mobi_market::store::Database;
use tempfile::tempdir;

#[tokio::test]
async fn quantities_are_kept_in_time_order_and_apart_from_shared_snapshots() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test_qty.db")).expect("DB 생성 실패");
    let before = db.get_all_snapshots_grouped(5000).await.unwrap().len();

    db.add_quantity("시험품목ZZ", "2027-01-02 11:00:00", 20).await.unwrap();
    db.add_quantity("시험품목", "2027-01-02 10:00:00", 10).await.unwrap();

    let records = db.get_quantities().await.unwrap();
    assert_eq!(
        records["시험품목"],
        [("2027-01-02 10:00:00".to_string(), 10), ("2027-01-02 11:00:00".to_string(), 20)]
    );
    assert_eq!(db.get_all_snapshots_grouped(5000).await.unwrap().len(), before);

    // 공유 자료는 없는 시각만 더하고, 수량이 없는 예전 자료도 받아들인다
    let shared = r#"{"quantities":[["시험품목","2027-01-02 11:00:00",99],["새품목","2027-01-01 00:00:00",5]]}"#;
    assert_eq!(db.merge_quantities_json(shared).await.unwrap(), 1);
    assert_eq!(db.merge_quantities_json(r#"{"recipes":[]}"#).await.unwrap(), 0);
    let records = db.get_quantities().await.unwrap();
    assert_eq!(records["시험품목"].last().unwrap().1, 20);
    assert_eq!(records["새품목"], [("2027-01-01 00:00:00".to_string(), 5)]);
}

#[tokio::test]
async fn last_collection_keeps_only_the_latest_time() {
    let dir = tempdir().unwrap();
    let db = Database::new(&dir.path().join("test_last.db")).expect("DB 생성 실패");
    assert_eq!(db.get_last_collection().await.unwrap(), None);
    db.set_last_collection(100).await.unwrap();
    db.set_last_collection(200).await.unwrap();
    assert_eq!(db.get_last_collection().await.unwrap(), Some(200));
}

#[tokio::test]
async fn test_favorites_crud_and_deduplication() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("test_fav.db");
    let db = Database::new(&db_path).expect("DB 생성 실패");

    // 초기 상태 확인 (0개)
    let favs = db.get_all_favorites().await.expect("조회 실패");
    assert!(favs.is_empty());

    // 1. 찜 추가
    db.add_favorite("마력 깃든 용비늘").await.expect("추가 실패");
    db.add_favorite("듀얼소드ZZ").await.expect("추가 실패");

    let favs = db.get_all_favorites().await.expect("조회 실패");
    assert_eq!(favs.len(), 2);
    assert!(favs.contains("마력 깃든 용비늘"));
    assert!(favs.contains("듀얼소드ZZ"));

    // 2. 중복 찜 시도 (INSERT OR IGNORE 검증)
    db.add_favorite("마력 깃든 용비늘").await.expect("중복 추가 시도 실패");
    let favs = db.get_all_favorites().await.expect("조회 실패");
    assert_eq!(favs.len(), 2);

    // 3. 찜 삭제
    db.remove_favorite("마력 깃든 용비늘").await.expect("삭제 실패");
    let favs = db.get_all_favorites().await.expect("조회 실패");
    assert_eq!(favs.len(), 1);
    assert!(!favs.contains("마력 깃든 용비늘"));
    assert!(favs.contains("듀얼소드ZZ"));
}
