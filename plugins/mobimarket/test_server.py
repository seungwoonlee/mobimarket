"""python -m unittest discover -s plugins/mobimarket -v"""
import io
import json
import os
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest import mock

PLUGIN_DIR = Path(__file__).resolve().parent
if str(PLUGIN_DIR) not in sys.path:
    sys.path.insert(0, str(PLUGIN_DIR))

import server


def _init_db(db_path: str, recipes=(), snapshots=()) -> None:
    with closing(sqlite3.connect(db_path)) as conn, conn:
        conn.execute(
            "CREATE TABLE recipes (display_name, produced_per_craft, success_rate, critical_success_rate, ingredients_json)"
        )
        conn.execute(
            "CREATE TABLE market_snapshots (id INTEGER PRIMARY KEY, item_name, min_unit_price, in_stock, scraped_at)"
        )
        if recipes:
            conn.executemany("INSERT INTO recipes VALUES (?, ?, ?, ?, ?)", recipes)
        if snapshots:
            conn.executemany(
                "INSERT INTO market_snapshots (id, item_name, min_unit_price, in_stock, scraped_at) VALUES (?, ?, ?, ?, ?)",
                snapshots,
            )


def _run_rpc(lines: list[str]) -> list[dict]:
    stdin = io.StringIO("\n".join(lines) + "\n")
    stdout = io.StringIO()
    with mock.patch.object(sys, "stdin", stdin), mock.patch.object(sys, "stdout", stdout):
        server.main()
    return [json.loads(line) for line in stdout.getvalue().splitlines() if line.strip()]


class CraftCostTest(unittest.TestCase):
    def test_recommendation_accounts_for_success_rate(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                recipes=[
                    ("완제품", 1, 50.0, 0.0, json.dumps([{"DisplayName": "재료", "Required": 1}])),
                ],
                snapshots=[
                    (1, "완제품", 150, 1, "2026-12-01 00:00:00"),
                    (2, "재료", 100, 1, "2026-12-01 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                res = server.tool_calculate_craft("완제품")

        # 성공률 50%: 1개를 얻는 기대 재료비는 200이라 150에 사는 편이 낫다
        self.assertEqual(res["total_material_cost"], 200)
        self.assertEqual(res["expected_net_profit"], -65)
        self.assertEqual(res["craft_vs_buy"]["recommended_action"], "buy")
        self.assertEqual(res["craft_vs_buy"]["sell_materials_net_if_owned"], 180)

    def test_material_price_exists_product_missing(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                recipes=[
                    ("완제품", 1, 100.0, 0.0, json.dumps([{"DisplayName": "재료", "Required": 2}])),
                ],
                snapshots=[
                    (1, "재료", 100, 1, "2026-12-01 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                res = server.tool_calculate_craft("완제품")

        self.assertEqual(res["total_material_cost"], 200)
        self.assertIsNone(res["finished_item_market_price"])
        self.assertEqual(res["missing_prices"], ["완제품"])

    def test_all_materials_missing_and_product_missing(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                recipes=[
                    ("완제품", 1, 100.0, 0.0, json.dumps([{"DisplayName": "재료A", "Required": 1}])),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                res = server.tool_calculate_craft("완제품")

        self.assertIsNone(res["total_material_cost"])
        self.assertIsNone(res["finished_item_market_price"])
        self.assertEqual(res["missing_prices"], ["완제품", "재료A"])

    def test_finished_item_zero_price_treated_as_missing(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                recipes=[
                    ("완제품", 1, 100.0, 0.0, json.dumps([{"DisplayName": "재료", "Required": 1}])),
                ],
                snapshots=[
                    (1, "완제품", 0, 1, "2026-12-01 00:00:00"),
                    (2, "재료", 100, 1, "2026-12-01 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                res = server.tool_calculate_craft("완제품")

        self.assertIsNone(res["finished_item_market_price"])
        self.assertIn("완제품", res["missing_prices"])
        self.assertEqual(res["total_material_cost"], 100)

    def test_success_override_variants_and_nan(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                recipes=[
                    ("완제품", 1, 50.0, 0.0, json.dumps([{"DisplayName": "재료", "Required": 1}])),
                ],
                snapshots=[
                    (1, "완제품", 200, 1, "2026-12-01 00:00:00"),
                    (2, "재료", 100, 1, "2026-12-01 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                r0 = server.tool_calculate_craft("완제품", success_override=0)
                r05 = server.tool_calculate_craft("완제품", success_override=0.5)
                r1 = server.tool_calculate_craft("완제품", success_override=1.0)
                r50 = server.tool_calculate_craft("완제품", success_override=50)
                r100 = server.tool_calculate_craft("완제품", success_override=100)
                with self.assertRaises(ValueError):
                    server.tool_calculate_craft("완제품", success_override=float("nan"))

        # 0%, 0.5%, 1.0%는 모두 백분율 그대로 처리되며 0.01 하한 클램프 적용
        self.assertEqual(r0["expected_yield_per_craft"], 0.01)
        self.assertEqual(r0["total_material_cost"], 10000)
        self.assertEqual(r05["expected_yield_per_craft"], 0.01)
        self.assertEqual(r05["total_material_cost"], 10000)
        self.assertEqual(r1["expected_yield_per_craft"], 0.01)
        self.assertEqual(r1["total_material_cost"], 10000)
        # 50%
        self.assertEqual(r50["total_material_cost"], 200)
        # 100%
        self.assertEqual(r100["total_material_cost"], 100)

    def test_zero_cost_material_and_per_material_sell_net(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                recipes=[
                    (
                        "완제품",
                        1,
                        100.0,
                        0.0,
                        json.dumps([
                            {"DisplayName": "세공된 페리도트ZZ", "Required": 5},
                            {"DisplayName": "재료A", "Required": 1},
                            {"DisplayName": "재료B", "Required": 1},
                        ]),
                    ),
                ],
                snapshots=[
                    (1, "완제품", 100, 1, "2026-12-01 00:00:00"),
                    (2, "재료A", 5, 1, "2026-12-01 00:00:00"),
                    (3, "재료B", 5, 1, "2026-12-01 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                res = server.tool_calculate_craft("완제품")

        # 세공된 페리도트ZZ는 0원 취급
        self.assertEqual(res["total_material_cost"], 10)
        # 재료별 round(5 * 0.9) = 4 (파이썬 banker's rounding round(4.5) == 4) -> 합계 8 (총합 round(10 * 0.9) = 9와 다름)
        self.assertEqual(res["craft_vs_buy"]["sell_materials_net_if_owned"], 8)
        self.assertEqual(res["ingredients"][0]["cost"], 0)

    def test_malformed_ingredients_json_ignored(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                recipes=[
                    (
                        "완제품",
                        1,
                        100.0,
                        0.0,
                        json.dumps([
                            "not-a-dict",
                            {"DisplayName": 123, "Required": 1},
                            {"DisplayName": "이상한수량", "Required": "abc"},
                            {"DisplayName": "음수수량", "Required": -1},
                            {"DisplayName": "정상재료", "Required": 2},
                        ]),
                    ),
                ],
                snapshots=[
                    (1, "완제품", 300, 1, "2026-12-01 00:00:00"),
                    (2, "정상재료", 100, 1, "2026-12-01 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                res = server.tool_calculate_craft("완제품")

        self.assertEqual(len(res["ingredients"]), 1)
        self.assertEqual(res["ingredients"][0]["name"], "정상재료")
        self.assertEqual(res["total_material_cost"], 200)


class MarketQueryAndRpcTest(unittest.TestCase):
    def test_list_monitored_prefers_latest_scraped_at_over_id(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                snapshots=[
                    (1, "아이템A", 500, 1, "2026-12-02 12:00:00"),
                    (2, "아이템A", 100, 1, "2026-12-01 12:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                res = server.tool_list_monitored()

        self.assertEqual(res["total_count"], 1)
        self.assertEqual(res["items"][0]["current_price"], 500)
        self.assertEqual(res["items"][0]["scraped_at"], "2026-12-02 12:00:00")

    def test_get_price_bidirectional_and_multi_zz_suffix(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            _init_db(
                db,
                snapshots=[
                    (1, "용비늘", 1000, 1, "2026-12-01 00:00:00"),
                    (2, "용비늘ZZ", 1200, 1, "2026-12-02 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": db}):
                r_base = server.tool_get_price("용비늘")
                r_zz = server.tool_get_price("용비늘ZZ")
                r_multi = server.tool_get_price("용비늘ZZZZ")

        self.assertEqual(r_base["current_price"], 1200)
        self.assertEqual(r_zz["current_price"], 1200)
        self.assertEqual(r_multi["current_price"], 1200)
        self.assertEqual(r_multi["snapshot_count"], 2)

    def test_main_json_rpc_error_handling(self):
        responses = _run_rpc([
            "{not valid json",
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": ["not-dict"]}),
            json.dumps({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {"name": "mobi_market_get_price", "arguments": "not-dict"},
            }),
            json.dumps({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": "mobi_market_get_price", "arguments": {"item_name": 123}},
            }),
            json.dumps({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "mobi_market_calculate_craft",
                    "arguments": {"recipe_name": "완제품", "success_override": "invalid"},
                },
            }),
        ])
        codes = [r["error"]["code"] for r in responses]
        self.assertEqual(codes, [-32700, -32602, -32602, -32602, -32602])


if __name__ == "__main__":
    unittest.main()
