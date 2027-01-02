//! 가짜 게임 CLI로 수집기 동작을 확인한다. 환경 변수를 바꾸므로 이 파일에는 테스트를 하나만 둔다
#![cfg(windows)]

use mobi_market::cli::CliClient;
use mobi_market::collector::Collector;
use mobi_market::store::Database;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn rejected_prices_are_not_recorded_and_requests_during_collection_do_not_repeat_it() {
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("cli.cmd");
    // 상태는 연결됨, 나머지는 종료 코드 0으로 거절 (게임 CLI의 실제 거절 방식)
    std::fs::write(
        &cli,
        "@echo off\r\nif \"%1\"==\"status\" (echo {\"pipe\":\"connected\"}) else (echo {\"error\":\"rate_limited\",\"message\":\"x\"})\r\n",
    )
    .unwrap();
    std::env::set_var("MOBIMARKET_CLI_PATH", &cli);

    let db = Database::new(&dir.path().join("test.db")).unwrap();
    let collector = Collector::new(Arc::new(CliClient::new()), db.clone(), 1800);
    collector.clone().start_background_loop();

    // 기록이 없으므로 바로 수집을 시작한다. 수집 중에 들어온 요청은 그 수집으로 채워진다
    while !collector.is_collecting.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    collector.request_immediate_run();
    while collector.is_collecting.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(!collector.is_collecting.load(Ordering::Acquire));
    assert_eq!(collector.collection_epoch.load(Ordering::Acquire), 1, "연달아 두 번 수집하지 않는다");

    assert_eq!(db.get_last_collection().await.unwrap(), None, "거절된 수집은 마친 것으로 남기지 않는다");
}
