#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
MobiMarket 데이터 추출 유틸리티 (export_market_json.py)
SQLite 데이터베이스에서 최신 시세 및 레시피 정보를 JSON 파일로 내보냅니다.
"""

import os
import sys
import json
import sqlite3
import tempfile
from contextlib import closing
from pathlib import Path


def strip_zz(name: str) -> str:
    """아이템명 끝의 ZZ 접미사를 반복 제거한다."""
    trimmed = name.strip()
    while trimmed.endswith("ZZ"):
        trimmed = trimmed[:-2]
    return trimmed


def get_db_path() -> Path | None:
    env_path = os.environ.get("MOBIMARKET_DB_PATH")
    if env_path:
        p = Path(env_path)
        return p if p.exists() else None

    root_dir = Path(__file__).resolve().parent.parent
    candidates = [
        root_dir / "data" / "mobi_market.db",
        root_dir / "target" / "release" / "mobi_market.db",
        root_dir / "target" / "debug" / "mobi_market.db",
        root_dir / "mobi_market.db",
        Path("data/mobi_market.db"),
        Path("target/release/mobi_market.db"),
        Path("target/debug/mobi_market.db"),
        Path("mobi_market.db"),
    ]
    for c in candidates:
        if c.exists():
            return c
    return None


def _atomic_write_json(target: Path, data: dict) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="w",
            encoding="utf-8",
            dir=target.parent,
            prefix=f".{target.name}.",
            suffix=".tmp",
            delete=False,
        ) as tmp_f:
            tmp_path = Path(tmp_f.name)
            json.dump(data, tmp_f, ensure_ascii=False, indent=2)
            tmp_f.flush()
            os.fsync(tmp_f.fileno())
        os.replace(tmp_path, target)
    except Exception:
        if tmp_path is not None:
            tmp_path.unlink(missing_ok=True)
        raise


def export_data(output_path: str = "web/market_data.json"):
    db_path = get_db_path()
    if db_path is None:
        print("[ERROR] MobiMarket SQLite DB 파일을 찾을 수 없습니다.")
        sys.exit(1)

    db_uri = f"{db_path.resolve().as_uri()}?mode=ro"
    with closing(sqlite3.connect(db_uri, uri=True)) as conn:
        conn.execute("PRAGMA busy_timeout = 5000;")
        cur = conn.cursor()

        # '사용자 추가' 제외 대상(ZZ 정규화 집합)
        excluded_bases: set[str] = set()
        cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name='monitored_items'")
        if cur.fetchone():
            cur.execute("SELECT item_name FROM monitored_items WHERE group_name = '사용자 추가'")
            for (item_name,) in cur.fetchall():
                if isinstance(item_name, str) and item_name.strip():
                    excluded_bases.add(strip_zz(item_name))

        # 1. 모니터링 품목 및 최신 시세
        cur.execute("""
            SELECT item_name, min_unit_price, in_stock, scraped_at
            FROM (
                SELECT
                    item_name, min_unit_price, in_stock, scraped_at,
                    ROW_NUMBER() OVER (PARTITION BY item_name ORDER BY scraped_at DESC, id DESC) AS rn
                FROM market_snapshots
            )
            WHERE rn = 1
            ORDER BY item_name ASC
        """)
        latest_items = [
            {
                "name": row[0],
                "price": row[1],
                "in_stock": bool(row[2]),
                "scraped_at": row[3],
            }
            for row in cur.fetchall()
            if isinstance(row[0], str) and strip_zz(row[0]) not in excluded_bases
        ]

        # 2. 스냅샷 히스토리 (시간순 정렬)
        cur.execute("""
            SELECT item_name, min_unit_price, scraped_at
            FROM market_snapshots
            ORDER BY scraped_at ASC, id ASC
        """)
        history = {}
        for row in cur.fetchall():
            name, price, dt = row[0], row[1], row[2]
            if not isinstance(name, str) or strip_zz(name) in excluded_bases:
                continue
            history.setdefault(name, []).append({"price": price, "time": dt})

        # 3. 제작 레시피 (Owned=0 정제)
        cur.execute("""
            SELECT display_name, produced_per_craft, success_rate, critical_success_rate, ingredients_json
            FROM recipes
            ORDER BY display_name ASC
        """)
        recipes = []
        for row in cur.fetchall():
            try:
                raw_ings = json.loads(row[4])
            except Exception:
                raw_ings = []
            sanitized_ings = []
            if isinstance(raw_ings, list):
                for ing in raw_ings:
                    if not isinstance(ing, dict):
                        continue
                    item_copy = dict(ing)
                    item_copy["Owned"] = 0
                    sanitized_ings.append(item_copy)
            recipes.append({
                "name": row[0],
                "produced": row[1],
                "success_rate": row[2],
                "critical_rate": row[3],
                "ingredients": sanitized_ings,
            })

    data = {
        "latest_items": latest_items,
        "history": history,
        "recipes": recipes,
    }

    out_file = Path(output_path)
    _atomic_write_json(out_file, data)

    print(f"[OK] {len(latest_items)}개 품목, {len(recipes)}개 레시피가 {out_file}에 저장되었습니다.")


if __name__ == "__main__":
    export_data()
