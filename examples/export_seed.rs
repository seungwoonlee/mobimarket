//! 로컬 DB의 최신 시세를 data/bundled_seed.json에 합친다 (배포 전 내장 자료 갱신용).
//! 앱의 "서버와 동기화"와 같은 규칙을 쓰므로 기존 기록은 지우지 않고 찜·보유 수량·직접 추가한 품목은 넣지 않는다.
//!
//! 사용법: cargo run --example export_seed [DB 경로]

use mobi_market::store::Database;
use rusqlite::{Connection, OpenFlags};

const OUTPUT: &str = "data/bundled_seed.json";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = std::env::args().nth(1).unwrap_or_else(|| "target/release/mobi_market.db".to_string());

    // 앱이 쓰는 DB를 건드리지 않도록 읽기 전용으로 열어 사본을 만든다
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("copy.db");
    Connection::open_with_flags(&source, OpenFlags::SQLITE_OPEN_READ_ONLY)?
        .execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;

    let db = Database::new(&copy)?;
    let current = std::fs::read_to_string(OUTPUT)?;
    match db.build_shared_upload(&current, "9999").await? {
        Some(new) => {
            let temp = format!("{OUTPUT}.tmp");
            std::fs::write(&temp, &new.json)?;
            std::fs::rename(&temp, OUTPUT)?;
            println!("시세 {}건, 매물수량 {}건을 더했습니다: {OUTPUT}", new.snapshots, new.quantities);
        }
        None => println!("더할 새 자료가 없습니다."),
    }
    Ok(())
}
