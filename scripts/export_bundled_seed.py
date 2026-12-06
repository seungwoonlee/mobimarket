#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
MobiMarket 배포용 내장 시드 데이터 추출 유틸리티 (export_bundled_seed.py)
- 로컬 SQLite DB에서 레시피 및 공개 거래소 시세 스냅샷을 추출하여 data/bundled_seed.json 생성
- 개인정보 차단 원칙:
  1. favorites(찜 목록) 및 '사용자 추가' 모니터링 품목/시세 완전 제외
  2. recipes 내 모든 재료의 Owned(개인 보유 수량)를 0으로 강제 초기화
  3. 결정적 정렬(display_name ASC / scraped_at ASC, id ASC)로 Git diff 최소화
"""

import json
import sqlite3
from contextlib import closing
from pathlib import Path

SOURCE_DB = Path("target/release/mobi_market.db")
OUTPUT_JSON = Path("data/bundled_seed.json")


def export_bundled_seed(source_db: Path = SOURCE_DB, output_json: Path = OUTPUT_JSON) -> None:
    if not source_db.exists():
        raise FileNotFoundError(f"소스 DB를 찾을 수 없습니다: {source_db}")

    with closing(sqlite3.connect(f"file:{source_db.resolve()}?mode=ro", uri=True)) as conn:
        cur = conn.cursor()

        # 1. 레시피 추출 (Owned 필드 0으로 초기화)
        cur.execute(
            """
            SELECT display_name, produced_per_craft, success_rate, critical_success_rate, ingredients_json
            FROM recipes
            ORDER BY display_name ASC
            """
        )
        recipes = []
        for display_name, produced, succ, crit, ing_json in cur.fetchall():
            raw_ings = json.loads(ing_json)
            sanitized_ings = []
            for ing in raw_ings:
                sanitized_ings.append(
                    {
                        "DisplayName": ing["DisplayName"],
                        "Required": int(ing["Required"]),
                        "Owned": 0,
                    }
                )
            recipes.append(
                {
                    "display_name": display_name,
                    "produced_per_craft": int(produced),
                    "success_rate": float(succ),
                    "critical_success_rate": float(crit),
                    "ingredients_json": json.dumps(
                        sanitized_ings, ensure_ascii=False, separators=(",", ":")
                    ),
                }
            )

        # 2. 공개 시세 스냅샷 추출 ('사용자 추가' 품목 제외, 시간순 정렬)
        cur.execute(
            """
            SELECT item_name, rarity, star, season, min_unit_price, in_stock, scraped_at
            FROM market_snapshots
            WHERE item_name NOT IN (
                SELECT item_name FROM monitored_items WHERE group_name = '사용자 추가'
            )
            ORDER BY scraped_at ASC, id ASC
            """
        )
        snapshots = []
        for item_name, rarity, star, season, price, in_stock, scraped_at in cur.fetchall():
            snapshots.append(
                [
                    item_name,
                    rarity,
                    star,
                    season,
                    int(price),
                    1 if in_stock else 0,
                    scraped_at,
                ]
            )

    payload = {
        "recipes": recipes,
        "snapshots": snapshots,
    }
    output_json.parent.mkdir(parents=True, exist_ok=True)
    with open(output_json, "w", encoding="utf-8", newline="\n") as f:
        json.dump(payload, f, ensure_ascii=False, separators=(",", ":"))

    size_kb = output_json.stat().st_size / 1024.0
    print(
        f"[OK] {len(recipes)}개 레시피(Owned=0 정제), {len(snapshots)}개 시세 스냅샷 -> "
        f"{output_json} ({size_kb:.1f} KB)"
    )


if __name__ == "__main__":
    export_bundled_seed()
