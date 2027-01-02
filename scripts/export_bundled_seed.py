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

import argparse
import json
import os
import sqlite3
import tempfile
from contextlib import closing
from pathlib import Path

SOURCE_DB = Path("target/release/mobi_market.db")
OUTPUT_JSON = Path("data/bundled_seed.json")


def strip_zz(name: str) -> str:
    """아이템명 끝의 ZZ 접미사를 반복 제거한다."""
    trimmed = name.strip()
    while trimmed.endswith("ZZ"):
        trimmed = trimmed[:-2]
    return trimmed


def _atomic_write_json(target: Path, payload: dict) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="w",
            encoding="utf-8",
            newline="\n",
            dir=target.parent,
            prefix=f".{target.name}.",
            suffix=".tmp",
            delete=False,
        ) as tmp_f:
            tmp_path = Path(tmp_f.name)
            json.dump(payload, tmp_f, ensure_ascii=False, separators=(",", ":"))
            tmp_f.flush()
            os.fsync(tmp_f.fileno())
        os.replace(tmp_path, target)
    except Exception:
        if tmp_path is not None:
            tmp_path.unlink(missing_ok=True)
        raise


def export_bundled_seed(source_db: Path | None = None, output_json: Path = OUTPUT_JSON) -> None:
    if source_db is None:
        env_path = os.environ.get("MOBIMARKET_DB_PATH")
        source_db = Path(env_path) if env_path else SOURCE_DB

    if not source_db.exists():
        raise FileNotFoundError(f"소스 DB를 찾을 수 없습니다: {source_db}")

    db_uri = f"{source_db.resolve().as_uri()}?mode=ro"
    with closing(sqlite3.connect(db_uri, uri=True)) as conn:
        conn.execute("PRAGMA busy_timeout = 5000;")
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
            try:
                raw_ings = json.loads(ing_json)
            except Exception:
                print(f"[WARN] 레시피 '{display_name}' ingredients_json 파싱 실패 - 빈 배열로 처리합니다.")
                raw_ings = []
            sanitized_ings = []
            if isinstance(raw_ings, list):
                for ing in raw_ings:
                    if not isinstance(ing, dict):
                        continue
                    ing_name = ing.get("DisplayName")
                    if not isinstance(ing_name, str) or not ing_name.strip():
                        continue
                    try:
                        required = int(ing.get("Required", 0))
                    except (TypeError, ValueError):
                        continue
                    sanitized_ings.append(
                        {
                            "DisplayName": ing_name,
                            "Required": required,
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

        # 2. '사용자 추가' 제외 대상(ZZ 정규화 집합) 조회
        excluded_bases: set[str] = set()
        cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name='monitored_items'")
        if cur.fetchone():
            cur.execute("SELECT item_name FROM monitored_items WHERE group_name = '사용자 추가'")
            for (item_name,) in cur.fetchall():
                if isinstance(item_name, str) and item_name.strip():
                    excluded_bases.add(strip_zz(item_name))

        # 3. 공개 시세 스냅샷 추출 ('사용자 추가' 및 ZZ 변형 제외, 시간순 정렬)
        cur.execute(
            """
            SELECT item_name, rarity, star, season, min_unit_price, in_stock, scraped_at
            FROM market_snapshots
            ORDER BY scraped_at ASC, id ASC
            """
        )
        snapshots = []
        for item_name, rarity, star, season, price, in_stock, scraped_at in cur.fetchall():
            if not isinstance(item_name, str) or strip_zz(item_name) in excluded_bases:
                continue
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

        # 4. 품목별 최신 매물수량 ('사용자 추가' 제외, 이름은 ZZ를 뗀 상태로 저장돼 있음)
        quantities = []
        cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name='item_quantities'")
        if cur.fetchone():
            cur.execute("SELECT item_name, MAX(recorded_at), quantity FROM item_quantities GROUP BY item_name")
            quantities = [list(row) for row in cur.fetchall() if strip_zz(row[0]) not in excluded_bases]

    payload = {
        "recipes": recipes,
        "snapshots": snapshots,
        "quantities": quantities,
    }
    _atomic_write_json(output_json, payload)

    size_kb = output_json.stat().st_size / 1024.0
    print(
        f"[OK] {len(recipes)}개 레시피(Owned=0 정제), {len(snapshots)}개 시세 스냅샷, "
        f"{len(quantities)}개 매물수량 -> "
        f"{output_json} ({size_kb:.1f} KB)"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="MobiMarket 배포용 내장 시드 데이터 추출기")
    parser.add_argument("--db", type=Path, default=None, help="소스 SQLite DB 경로 (기본: MOBIMARKET_DB_PATH 또는 target/release/mobi_market.db)")
    parser.add_argument("--output", type=Path, default=OUTPUT_JSON, help="출력 JSON 경로 (기본: data/bundled_seed.json)")
    args = parser.parse_args()
    export_bundled_seed(source_db=args.db, output_json=args.output)
