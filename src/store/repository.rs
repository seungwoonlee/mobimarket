use crate::config::{alt_zz_name, strip_zz_suffix};
use rusqlite::{params, Connection, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub id: i64,
    pub item_name: String,
    pub rarity: Option<String>,
    pub star: Option<i64>,
    pub season: Option<String>,
    pub min_unit_price: i64,
    pub in_stock: bool,
    pub scraped_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeRecord {
    pub display_name: String,
    #[serde(default)]
    pub variant: Option<i64>,
    pub produced_per_craft: i64,
    pub success_rate: f64,
    pub critical_success_rate: f64,
    pub ingredients_json: String,
    pub updated_at: String,
}

const BUNDLED_SEED_JSON: &str = include_str!("../../data/bundled_seed.json");

#[derive(Deserialize)]
struct BundledSeedPayload {
    recipes: Vec<BundledRecipe>,
    snapshots: Vec<BundledSnapshot>,
}

#[derive(Deserialize)]
struct BundledSnapshot(
    String,
    Option<String>,
    Option<i64>,
    Option<String>,
    i64,
    i64,
    String,
);

#[derive(Deserialize)]
struct BundledRecipe {
    display_name: String,
    produced_per_craft: i64,
    success_rate: f64,
    critical_success_rate: f64,
    ingredients_json: String,
}

pub type SnapshotBatchItem = (String, Option<String>, Option<i64>, Option<String>, i64, bool);
pub type RecipeBatchItem = (String, Option<i64>, i64, f64, f64, String);

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

fn local_now_str() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

impl Database {
    pub fn new(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;

        // 동시성 및 안정성 최적화 PRAGMA + 기본 테이블 생성
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA synchronous = NORMAL;

            -- 1. 마켓 시세 스냅샷 테이블
            CREATE TABLE IF NOT EXISTS market_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_name TEXT NOT NULL,
                rarity TEXT,
                star INTEGER,
                season TEXT,
                min_unit_price INTEGER NOT NULL,
                in_stock INTEGER NOT NULL,
                scraped_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );
            CREATE INDEX IF NOT EXISTS idx_snapshots_search 
                ON market_snapshots(item_name, rarity, star, season, scraped_at);
            CREATE INDEX IF NOT EXISTS idx_snapshots_item_time 
                ON market_snapshots(item_name, scraped_at);

            -- 2. 제작 레시피 테이블
            CREATE TABLE IF NOT EXISTS recipes (
                display_name TEXT PRIMARY KEY,
                variant INTEGER,
                produced_per_craft INTEGER NOT NULL DEFAULT 1,
                success_rate REAL DEFAULT 100.0,
                critical_success_rate REAL DEFAULT 0.0,
                ingredients_json TEXT NOT NULL,
                updated_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );

            -- 3. 사용자 모니터링 품목 테이블
            CREATE TABLE IF NOT EXISTS monitored_items (
                item_name TEXT PRIMARY KEY,
                group_name TEXT,
                added_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );

            -- 4. 사용자 관심 장비/아이템 찜(Favorites) 테이블
            CREATE TABLE IF NOT EXISTS favorites (
                item_name TEXT PRIMARY KEY,
                created_at DATETIME DEFAULT (datetime('now', 'localtime'))
            );
            "#,
        )?;

        // 기본 모니터링 품목 초기 시드 등록 및 폐기된 과거 기본 시드 자동 정리 (KST 기준 타임스탬프)
        let now_local = local_now_str();
        {
            let tx = conn.transaction()?;
            let current_defaults: HashSet<&str> = crate::config::DEFAULT_MONITORED_NAMES.iter().copied().collect();

            // 과거 버전(v1.2.0 등)에서 '기본' 시드로 등록되었다가 config에서 제거된 유령 품목(예: 단단한 무쇠괴) 정리
            let stale_default_items: Vec<String> = {
                let mut stmt = tx.prepare("SELECT item_name FROM monitored_items WHERE group_name = '기본'")?;
                let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
                let all_defaults = rows.collect::<Result<Vec<_>>>()?;
                all_defaults
                    .into_iter()
                    .filter(|name| !current_defaults.contains(name.as_str()))
                    .collect()
            };
            for stale in stale_default_items {
                tx.execute(
                    "DELETE FROM monitored_items WHERE item_name = ?1 AND group_name = '기본'",
                    params![stale],
                )?;
            }

            for &name in crate::config::DEFAULT_MONITORED_NAMES {
                let grp = if crate::config::GROUP_MATERIALS.contains(&name) {
                    "재료"
                } else {
                    "기본"
                };
                tx.execute(
                    "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, ?2, ?3)",
                    params![name, grp, &now_local],
                )?;
            }
            tx.commit()?;
        }

        // 트랜잭션 기반 멱등 마이그레이션 (실패 시 롤백 및 에러 전파로 이중 보정 원천 차단)
        let mut version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;

        // 마이그레이션 v1: 기존 UTC 저장 스냅샷을 OS 로컬 시간(KST)으로 1회 안전 보정
        if version < 1 {
            let tx = conn.transaction()?;
            tx.execute_batch(
                r#"
                UPDATE market_snapshots 
                SET scraped_at = datetime(scraped_at, 'localtime')
                WHERE scraped_at IS NOT NULL;

                PRAGMA user_version = 1;
                "#,
            )?;
            tx.commit()?;
            version = 1;
        }

        // 마이그레이션 v2: 신규 추가된 레시피 재료 및 가공재료 자동 보충
        if version < 2 {
            let tx = conn.transaction()?;
            for &name in crate::config::GROUP_MATERIALS {
                tx.execute(
                    "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, '재료', ?2)",
                    params![name, &now_local],
                )?;
            }
            tx.execute("PRAGMA user_version = 2;", [])?;
            tx.commit()?;
            version = 2;
        }

        // 마이그레이션 v3: 기존 DB monitored_items 테이블의 잔영/해연 장비 ZZ 접미사 정규화
        if version < 3 {
            let tx = conn.transaction()?;
            tx.execute_batch(
                r#"
                DELETE FROM monitored_items 
                WHERE (item_name LIKE '잔영%' OR item_name LIKE '해연%') 
                  AND item_name NOT LIKE '%ZZ'
                  AND (item_name || 'ZZ') IN (SELECT item_name FROM monitored_items);

                UPDATE monitored_items 
                SET item_name = item_name || 'ZZ' 
                WHERE (item_name LIKE '잔영%' OR item_name LIKE '해연%') 
                  AND item_name NOT LIKE '%ZZ';

                PRAGMA user_version = 3;
                "#,
            )?;
            tx.commit()?;
            version = 3;
        }

        // 마이그레이션 v4: recipes.variant 컬럼 멱등 추가(해연·혹한 등 변형 레시피) 및 서리·혹한 신규 재료 자동 등록
        if version < 4 {
            let tx = conn.transaction()?;
            let has_variant: bool = {
                let mut stmt = tx.prepare("PRAGMA table_info(recipes)")?;
                let cols = stmt
                    .query_map([], |row| row.get::<_, String>(1))?
                    .collect::<Result<Vec<_>>>()?;
                cols.iter().any(|c| c == "variant")
            };
            if !has_variant {
                tx.execute("ALTER TABLE recipes ADD COLUMN variant INTEGER;", [])?;
            }
            for &name in crate::config::GROUP_MATERIALS {
                tx.execute(
                    "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, '재료', ?2)",
                    params![name, &now_local],
                )?;
            }
            tx.execute("PRAGMA user_version = 4;", [])?;
            tx.commit()?;
            version = 4;
        }

        // 마이그레이션 v5: recipes의 잔영/서리/해연/혹한 장비 전체를 주요 품목(monitored_items)에 등록
        if version < 5 {
            let tx = conn.transaction()?;
            tx.execute(
                r#"
                INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at)
                SELECT display_name, '기본', ?1
                FROM recipes
                WHERE display_name LIKE '%잔영%'
                   OR display_name LIKE '%서리%'
                   OR display_name LIKE '%해연%'
                   OR display_name LIKE '%혹한%'
                "#,
                params![&now_local],
            )?;
            tx.execute("PRAGMA user_version = 5;", [])?;
            tx.commit()?;
        }

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// 배포 바이너리에 내장된 초기 레시피(개인 보유량 제거됨) 및 공개 시세 히스토리 시드 적재
    /// - 이미 레시피 또는 시세 스냅샷이 존재하는 DB에는 아무것도 덮어쓰지 않음 (100% 멱등성)
    /// - 둘 다 존재할 경우 대용량 JSON 파싱 자체를 생략(Lazy Deserialization)
    pub fn seed_bundled_data_if_empty(&self) -> Result<(usize, usize)> {
        let (need_recipes, need_snapshots) = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let recipe_cnt: i64 = conn.query_row("SELECT COUNT(*) FROM recipes", [], |r| r.get(0))?;
            let snap_cnt: i64 =
                conn.query_row("SELECT COUNT(*) FROM market_snapshots", [], |r| r.get(0))?;
            (recipe_cnt == 0, snap_cnt == 0)
        };

        if !need_recipes && !need_snapshots {
            return Ok((0, 0));
        }

        // 대용량 JSON 파싱은 Mutex 락 바깥에서 수행하여 동시 접근 블로킹 최소화
        let payload: BundledSeedPayload = serde_json::from_str(BUNDLED_SEED_JSON)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;

        let parsed_recipe_ingredients: Vec<Vec<String>> = if need_recipes {
            payload
                .recipes
                .iter()
                .map(|r| match serde_json::from_str::<Vec<crate::cli::CraftIngredient>>(&r.ingredients_json) {
                    Ok(ings) => ings.into_iter().map(|i| i.display_name).collect(),
                    Err(e) => {
                        tracing::warn!(
                            "내장 시드 레시피 재료 JSON 파싱 실패({}): {}",
                            r.display_name,
                            e
                        );
                        Vec::new()
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        let now_local = local_now_str();
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let recipe_cnt_now: i64 = conn.query_row("SELECT COUNT(*) FROM recipes", [], |r| r.get(0))?;
        let snap_cnt_now: i64 =
            conn.query_row("SELECT COUNT(*) FROM market_snapshots", [], |r| r.get(0))?;
        let do_recipes = need_recipes && recipe_cnt_now == 0;
        let do_snapshots = need_snapshots && snap_cnt_now == 0;
        if !do_recipes && !do_snapshots {
            return Ok((0, 0));
        }

        let tx = conn.transaction()?;
        let mut inserted_recipes = 0usize;
        let mut inserted_snapshots = 0usize;

        if do_recipes {
            let mut stmt_rec = tx.prepare_cached(
                r#"
                INSERT OR IGNORE INTO recipes
                    (display_name, produced_per_craft, success_rate, critical_success_rate, ingredients_json, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                "#,
            )?;
            let mut stmt_mon = tx.prepare_cached(
                "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, '재료', ?2)",
            )?;
            let mut stmt_mon_base = tx.prepare_cached(
                "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, '기본', ?2)",
            )?;

            for (r, ing_names) in payload.recipes.iter().zip(parsed_recipe_ingredients.iter()) {
                inserted_recipes += stmt_rec.execute(params![
                    r.display_name,
                    r.produced_per_craft,
                    r.success_rate,
                    r.critical_success_rate,
                    r.ingredients_json,
                    &now_local,
                ])?;
                if crate::config::SERIES_EQUIPMENT_KEYWORDS
                    .iter()
                    .any(|kw| r.display_name.contains(kw))
                {
                    stmt_mon_base.execute(params![r.display_name, &now_local])?;
                }
                for ing_name in ing_names {
                    stmt_mon.execute(params![ing_name, &now_local])?;
                }
            }
        }

        if do_snapshots {
            let mut stmt_snap = tx.prepare_cached(
                r#"
                INSERT INTO market_snapshots
                    (item_name, rarity, star, season, min_unit_price, in_stock, scraped_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                "#,
            )?;

            for BundledSnapshot(item_name, rarity, star, season, min_price, in_stock, scraped_at) in
                &payload.snapshots
            {
                inserted_snapshots += stmt_snap.execute(params![
                    item_name,
                    rarity,
                    star,
                    season,
                    min_price,
                    in_stock,
                    scraped_at,
                ])?;
            }
        }

        tx.commit()?;
        Ok((inserted_recipes, inserted_snapshots))
    }

    /// 원격 공유 시세 JSON(BundledSeedPayload 형식)을 로컬 DB에 중복 없이 병합한다.
    /// 기존 favorites, '사용자 추가' 품목, 로컬 레시피(Owned 포함)는 덮어쓰지 않는다.
    pub async fn merge_shared_json(&self, json_str: &str) -> Result<(usize, usize)> {
        let payload: BundledSeedPayload = serde_json::from_str(json_str)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;

        let parsed_recipe_ingredients: Vec<Vec<String>> = payload
            .recipes
            .iter()
            .map(
                |r| match serde_json::from_str::<Vec<crate::cli::CraftIngredient>>(
                    &r.ingredients_json,
                ) {
                    Ok(ings) => ings.into_iter().map(|i| i.display_name).collect(),
                    Err(e) => {
                        tracing::warn!(
                            "공유 시세 레시피 재료 JSON 파싱 실패({}): {}",
                            r.display_name,
                            e
                        );
                        Vec::new()
                    }
                },
            )
            .collect();

        let now_local = local_now_str();
        self.with_conn(move |conn| {
            let mut existing_keys: std::collections::HashSet<(String, String)> = {
                let mut stmt =
                    conn.prepare_cached("SELECT item_name, scraped_at FROM market_snapshots")?;
                let rows =
                    stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
                let mut set = std::collections::HashSet::new();
                for r in rows {
                    set.insert(r?);
                }
                set
            };

            let tx = conn.transaction()?;
            let mut inserted_recipes = 0usize;
            let mut inserted_snapshots = 0usize;

            {
                let mut stmt_rec = tx.prepare_cached(
                    r#"
                    INSERT OR IGNORE INTO recipes
                        (display_name, produced_per_craft, success_rate, critical_success_rate, ingredients_json, updated_at)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    "#,
                )?;
                let mut stmt_mon = tx.prepare_cached(
                    "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, '재료', ?2)",
                )?;
                let mut stmt_mon_base = tx.prepare_cached(
                    "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, '기본', ?2)",
                )?;

                for (r, ing_names) in payload.recipes.iter().zip(parsed_recipe_ingredients.iter()) {
                    inserted_recipes += stmt_rec.execute(params![
                        r.display_name,
                        r.produced_per_craft,
                        r.success_rate,
                        r.critical_success_rate,
                        r.ingredients_json,
                        &now_local,
                    ])?;
                    if crate::config::SERIES_EQUIPMENT_KEYWORDS
                        .iter()
                        .any(|kw| r.display_name.contains(kw))
                    {
                        stmt_mon_base.execute(params![r.display_name, &now_local])?;
                    }
                    for ing_name in ing_names {
                        stmt_mon.execute(params![ing_name, &now_local])?;
                    }
                }
            }

            {
                let mut stmt_snap = tx.prepare_cached(
                    r#"
                    INSERT INTO market_snapshots
                        (item_name, rarity, star, season, min_unit_price, in_stock, scraped_at)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    "#,
                )?;

                for BundledSnapshot(
                    item_name,
                    rarity,
                    star,
                    season,
                    min_price,
                    in_stock,
                    scraped_at,
                ) in &payload.snapshots
                {
                    let key = (item_name.clone(), scraped_at.clone());
                    if existing_keys.insert(key) {
                        inserted_snapshots += stmt_snap.execute(params![
                            item_name,
                            rarity,
                            star,
                            season,
                            min_price,
                            in_stock,
                            scraped_at,
                        ])?;
                    }
                }
            }

            tx.commit()?;
            Ok((inserted_recipes, inserted_snapshots))
        })
        .await
    }

    /// 동기 rusqlite 작업을 Tokio blocking 스레드 풀로 오프로딩하는 공용 헬퍼
    async fn with_conn<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard)
        })
        .await
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?
    }

    /// 모니터링 품목 목록 조회
    pub async fn get_monitored_items(&self) -> Result<Vec<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT item_name FROM monitored_items ORDER BY added_at ASC")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut list = Vec::new();
            for r in rows {
                list.push(r?);
            }
            Ok(list)
        })
        .await
    }

    /// 모니터링 품목 추가
    pub async fn add_monitored_item(&self, item_name: &str, group_name: Option<&str>) -> Result<()> {
        let item_name = item_name.to_string();
        let group = group_name.unwrap_or("사용자 추가").to_string();
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT OR REPLACE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, ?2, ?3)",
                params![item_name, group, now_local],
            )?;
            Ok(())
        })
        .await
    }

    /// 모니터링 품목이 없을 때만 추가 (기존 등록 일자 및 메타데이터 보존)
    pub async fn add_monitored_item_ignore(&self, item_name: &str, group_name: &str) -> Result<()> {
        let item_name = item_name.to_string();
        let group_name = group_name.to_string();
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, ?2, ?3)",
                params![item_name, group_name, now_local],
            )?;
            Ok(())
        })
        .await
    }

    /// 모니터링 품목 배치 등록 (단일 트랜잭션, 기존 데이터 보존)
    pub async fn add_monitored_items_batch(&self, items: Vec<(String, String)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            {
                let mut stmt = tx.prepare_cached(
                    "INSERT OR IGNORE INTO monitored_items (item_name, group_name, added_at) VALUES (?1, ?2, ?3)",
                )?;
                for (item_name, group_name) in items {
                    stmt.execute(params![item_name, group_name, &now_local])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// 시세 스냅샷 배치 저장 (단일 트랜잭션, OS 로컬 타임존 KST 기준)
    pub async fn insert_snapshots_batch(
        &self,
        snapshots: Vec<SnapshotBatchItem>,
    ) -> Result<()> {
        if snapshots.is_empty() {
            return Ok(());
        }
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            {
                let mut stmt = tx.prepare_cached(
                    r#"
                    INSERT INTO market_snapshots (item_name, rarity, star, season, min_unit_price, in_stock, scraped_at)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    "#,
                )?;
                for (item_name, rarity, star, season, min_unit_price, in_stock) in snapshots {
                    stmt.execute(params![
                        item_name,
                        rarity,
                        star,
                        season,
                        min_unit_price,
                        in_stock as i64,
                        &now_local
                    ])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// 레시피 배치 Upsert (단일 트랜잭션)
    pub async fn upsert_recipes_batch(
        &self,
        recipes: Vec<RecipeBatchItem>,
    ) -> Result<()> {
        if recipes.is_empty() {
            return Ok(());
        }
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            {
                let mut stmt = tx.prepare_cached(
                    r#"
                    INSERT INTO recipes (display_name, variant, produced_per_craft, success_rate, critical_success_rate, ingredients_json, updated_at)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    ON CONFLICT(display_name) DO UPDATE SET
                        variant = excluded.variant,
                        produced_per_craft = excluded.produced_per_craft,
                        success_rate = excluded.success_rate,
                        critical_success_rate = excluded.critical_success_rate,
                        ingredients_json = excluded.ingredients_json,
                        updated_at = excluded.updated_at
                    "#,
                )?;
                for (display_name, variant, produced_per_craft, success_rate, critical_success_rate, ingredients_json) in recipes {
                    stmt.execute(params![
                        display_name,
                        variant,
                        produced_per_craft,
                        success_rate,
                        critical_success_rate,
                        ingredients_json,
                        &now_local
                    ])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// 모니터링 품목 제거
    pub async fn remove_monitored_item(&self, item_name: &str) -> Result<()> {
        let item_name = item_name.to_string();
        self.with_conn(move |conn| {
            conn.execute("DELETE FROM monitored_items WHERE item_name = ?1", params![item_name])?;
            Ok(())
        })
        .await
    }

    /// 시세 스냅샷 단건 저장 (OS 로컬 타임존 KST 기준)
    pub async fn insert_snapshot(
        &self,
        item_name: &str,
        rarity: Option<&str>,
        star: Option<i64>,
        season: Option<&str>,
        min_unit_price: i64,
        in_stock: bool,
    ) -> Result<()> {
        let item_name = item_name.to_string();
        let rarity = rarity.map(|s| s.to_string());
        let season = season.map(|s| s.to_string());
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            conn.execute(
                r#"
                INSERT INTO market_snapshots (item_name, rarity, star, season, min_unit_price, in_stock, scraped_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                "#,
                params![item_name, rarity, star, season, min_unit_price, in_stock as i64, now_local],
            )?;
            Ok(())
        })
        .await
    }

    /// 특정 아이템의 최신 스냅샷 조회 (ZZ 양방향 단일 쿼리 지원)
    #[allow(dead_code)]
    pub async fn get_latest_snapshot(&self, item_name: &str) -> Result<Option<SnapshotRecord>> {
        let name = item_name.to_string();
        let alt = alt_zz_name(&name);
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, item_name, rarity, star, season, min_unit_price, in_stock, scraped_at
                FROM market_snapshots
                WHERE item_name IN (?1, ?2)
                ORDER BY scraped_at DESC, id DESC
                LIMIT 1
                "#,
            )?;
            let mut rows = stmt.query(params![name, alt])?;
            if let Some(row) = rows.next()? {
                Ok(Some(SnapshotRecord {
                    id: row.get(0)?,
                    item_name: row.get(1)?,
                    rarity: row.get(2)?,
                    star: row.get(3)?,
                    season: row.get(4)?,
                    min_unit_price: row.get(5)?,
                    in_stock: row.get::<_, i64>(6)? != 0,
                    scraped_at: row.get(7)?,
                }))
            } else {
                Ok(None)
            }
        })
        .await
    }

    /// 모든 아이템의 최신 최저가 일괄 조회 (scraped_at DESC, id DESC 기준 통일)
    #[allow(dead_code)]
    pub async fn get_all_latest_prices(&self) -> Result<Vec<(String, i64)>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT item_name, min_unit_price
                FROM (
                    SELECT
                        item_name, min_unit_price,
                        ROW_NUMBER() OVER (PARTITION BY item_name ORDER BY scraped_at DESC, id DESC) AS rn
                    FROM market_snapshots
                )
                WHERE rn = 1
                "#,
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            let mut list = Vec::new();
            for r in rows {
                list.push(r?);
            }
            Ok(list)
        })
        .await
    }

    /// 모든 아이템의 최신 최저가 맵 조회 (scraped_at/id 최신순 정렬 + ZZ 양방향 인덱싱)
    pub async fn get_all_latest_price_map(&self) -> Result<HashMap<String, i64>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT item_name, min_unit_price
                FROM (
                    SELECT
                        item_name, min_unit_price, scraped_at, id,
                        ROW_NUMBER() OVER (PARTITION BY item_name ORDER BY scraped_at DESC, id DESC) AS rn
                    FROM market_snapshots
                )
                WHERE rn = 1
                ORDER BY scraped_at ASC, id ASC
                "#,
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            let mut map = HashMap::new();
            for r in rows {
                let (name, price) = r?;
                let alt = alt_zz_name(&name);
                map.insert(alt, price);
                map.insert(name, price);
            }
            Ok(map)
        })
        .await
    }

    /// 특정 아이템의 최근 N개 스냅샷을 시간순(오름차순)으로 조회 (ZZ 양방향 이력 통합)
    #[allow(dead_code)]
    pub async fn get_snapshot_history(&self, item_name: &str, limit: i64) -> Result<Vec<SnapshotRecord>> {
        let name = item_name.to_string();
        let alt = alt_zz_name(&name);
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, item_name, rarity, star, season, min_unit_price, in_stock, scraped_at
                FROM (
                    SELECT id, item_name, rarity, star, season, min_unit_price, in_stock, scraped_at
                    FROM market_snapshots
                    WHERE item_name IN (?1, ?2)
                    ORDER BY scraped_at DESC, id DESC
                    LIMIT ?3
                )
                ORDER BY scraped_at ASC, id ASC
                "#,
            )?;
            let rows = stmt.query_map(params![name, alt, limit], |row| {
                Ok(SnapshotRecord {
                    id: row.get(0)?,
                    item_name: row.get(1)?,
                    rarity: row.get(2)?,
                    star: row.get(3)?,
                    season: row.get(4)?,
                    min_unit_price: row.get(5)?,
                    in_stock: row.get::<_, i64>(6)? != 0,
                    scraped_at: row.get(7)?,
                })
            })?;
            let mut list = Vec::new();
            for r in rows {
                list.push(r?);
            }
            Ok(list)
        })
        .await
    }

    /// 전체 아이템의 최근 N개 스냅샷을 단일 쿼리로 일괄 조회 (N+1 제거, ZZ 접미사 제거 정규화 키로 병합)
    pub async fn get_all_snapshots_grouped(&self, per_item_limit: i64) -> Result<HashMap<String, Vec<SnapshotRecord>>> {
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, item_name, rarity, star, season, min_unit_price, in_stock, scraped_at
                FROM (
                    SELECT
                        id, item_name, rarity, star, season, min_unit_price, in_stock, scraped_at,
                        ROW_NUMBER() OVER (PARTITION BY item_name ORDER BY scraped_at DESC, id DESC) AS rn
                    FROM market_snapshots
                )
                WHERE rn <= ?1
                ORDER BY scraped_at ASC, id ASC
                "#,
            )?;
            let rows = stmt.query_map(params![per_item_limit], |row| {
                Ok(SnapshotRecord {
                    id: row.get(0)?,
                    item_name: row.get(1)?,
                    rarity: row.get(2)?,
                    star: row.get(3)?,
                    season: row.get(4)?,
                    min_unit_price: row.get(5)?,
                    in_stock: row.get::<_, i64>(6)? != 0,
                    scraped_at: row.get(7)?,
                })
            })?;

            let mut grouped: HashMap<String, Vec<SnapshotRecord>> = HashMap::new();
            for r in rows {
                let rec = r?;
                let base_key = strip_zz_suffix(&rec.item_name).to_string();
                grouped.entry(base_key).or_default().push(rec);
            }

            // ZZ 병합된 목록이 시간순을 유지하고 per_item_limit을 넘지 않도록 정리
            let limit_usize = per_item_limit.max(1) as usize;
            for snaps in grouped.values_mut() {
                snaps.sort_by(|a, b| a.scraped_at.cmp(&b.scraped_at).then_with(|| a.id.cmp(&b.id)));
                if snaps.len() > limit_usize {
                    let drop_n = snaps.len() - limit_usize;
                    snaps.drain(0..drop_n);
                }
            }

            Ok(grouped)
        })
        .await
    }

    /// 레시피 단건 Upsert (기존 시그니처 호환, variant=None)
    pub async fn upsert_recipe(
        &self,
        display_name: &str,
        produced_per_craft: i64,
        success_rate: f64,
        critical_success_rate: f64,
        ingredients_json: &str,
    ) -> Result<()> {
        self.upsert_recipe_with_variant(
            display_name,
            None,
            produced_per_craft,
            success_rate,
            critical_success_rate,
            ingredients_json,
        )
        .await
    }

    /// 레시피 단건 Upsert (variant 지정 가능)
    pub async fn upsert_recipe_with_variant(
        &self,
        display_name: &str,
        variant: Option<i64>,
        produced_per_craft: i64,
        success_rate: f64,
        critical_success_rate: f64,
        ingredients_json: &str,
    ) -> Result<()> {
        let display_name = display_name.to_string();
        let ingredients_json = ingredients_json.to_string();
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            conn.execute(
                r#"
                INSERT INTO recipes (display_name, variant, produced_per_craft, success_rate, critical_success_rate, ingredients_json, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(display_name) DO UPDATE SET
                    variant = excluded.variant,
                    produced_per_craft = excluded.produced_per_craft,
                    success_rate = excluded.success_rate,
                    critical_success_rate = excluded.critical_success_rate,
                    ingredients_json = excluded.ingredients_json,
                    updated_at = excluded.updated_at
                "#,
                params![display_name, variant, produced_per_craft, success_rate, critical_success_rate, ingredients_json, now_local],
            )?;
            Ok(())
        })
        .await
    }

    /// 전체 레시피 조회 (잔영/서리/해연/혹한 필터 지원)
    pub async fn get_recipes(&self, pattern: Option<&str>) -> Result<Vec<RecipeRecord>> {
        let pattern = pattern.map(|p| format!("%{}%", p));
        self.with_conn(move |conn| {
            let mut list = Vec::new();
            if let Some(filter) = pattern {
                let mut stmt = conn.prepare(
                    "SELECT display_name, variant, produced_per_craft, success_rate, critical_success_rate, ingredients_json, updated_at FROM recipes WHERE display_name LIKE ?1 ORDER BY display_name ASC"
                )?;
                let rows = stmt.query_map(params![filter], |row| {
                    Ok(RecipeRecord {
                        display_name: row.get(0)?,
                        variant: row.get(1)?,
                        produced_per_craft: row.get(2)?,
                        success_rate: row.get(3)?,
                        critical_success_rate: row.get(4)?,
                        ingredients_json: row.get(5)?,
                        updated_at: row.get(6)?,
                    })
                })?;
                for r in rows {
                    list.push(r?);
                }
            } else {
                let mut stmt = conn.prepare(
                    "SELECT display_name, variant, produced_per_craft, success_rate, critical_success_rate, ingredients_json, updated_at FROM recipes ORDER BY display_name ASC"
                )?;
                let rows = stmt.query_map([], |row| {
                    Ok(RecipeRecord {
                        display_name: row.get(0)?,
                        variant: row.get(1)?,
                        produced_per_craft: row.get(2)?,
                        success_rate: row.get(3)?,
                        critical_success_rate: row.get(4)?,
                        ingredients_json: row.get(5)?,
                        updated_at: row.get(6)?,
                    })
                })?;
                for r in rows {
                    list.push(r?);
                }
            }
            Ok(list)
        })
        .await
    }

    /// 관심 장비/아이템 찜(Favorites) 추가
    pub async fn add_favorite(&self, item_name: &str) -> Result<()> {
        let item_name = item_name.to_string();
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            conn.execute(
                r#"
                INSERT OR IGNORE INTO favorites (item_name, created_at)
                VALUES (?1, ?2)
                "#,
                params![item_name, now_local],
            )?;
            Ok(())
        })
        .await
    }

    /// 관심 장비/아이템 찜(Favorites) 배치 추가 (단일 트랜잭션, 기존 항목 보존)
    pub async fn add_favorites_batch(&self, items: Vec<String>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let now_local = local_now_str();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            {
                let mut stmt = tx.prepare_cached(
                    "INSERT OR IGNORE INTO favorites (item_name, created_at) VALUES (?1, ?2)",
                )?;
                for item_name in items {
                    stmt.execute(params![item_name, &now_local])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// 관심 장비/아이템 찜(Favorites) 제거
    pub async fn remove_favorite(&self, item_name: &str) -> Result<()> {
        let item_name = item_name.to_string();
        self.with_conn(move |conn| {
            conn.execute(
                "DELETE FROM favorites WHERE item_name = ?1",
                params![item_name],
            )?;
            Ok(())
        })
        .await
    }

    /// 전체 찜(Favorites) 목록 조회
    pub async fn get_all_favorites(&self) -> Result<HashSet<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT item_name FROM favorites ORDER BY created_at DESC")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut set = HashSet::new();
            for r in rows {
                set.insert(r?);
            }
            Ok(set)
        })
        .await
    }
}
