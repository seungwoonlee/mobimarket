"""python -m unittest discover -s plugins/mobimarket"""
import json
import os
import sqlite3
import tempfile
import unittest
from contextlib import closing

import server


class CraftCostTest(unittest.TestCase):
    def test_recommendation_accounts_for_success_rate(self):
        with tempfile.TemporaryDirectory() as d:
            db = os.path.join(d, "t.db")
            with closing(sqlite3.connect(db)) as conn, conn:
                conn.execute("CREATE TABLE recipes (display_name, produced_per_craft, success_rate, critical_success_rate, ingredients_json)")
                conn.execute("CREATE TABLE market_snapshots (id INTEGER PRIMARY KEY, item_name, min_unit_price, in_stock, scraped_at)")
                conn.execute(
                    "INSERT INTO recipes VALUES ('완제품', 1, 50.0, 0.0, ?)",
                    (json.dumps([{"DisplayName": "재료", "Required": 1}]),),
                )
                conn.executemany(
                    "INSERT INTO market_snapshots (item_name, min_unit_price, in_stock, scraped_at) VALUES (?, ?, 1, '2026-12-01 00:00:00')",
                    [("완제품", 150), ("재료", 100)],
                )
            os.environ["MOBIMARKET_DB_PATH"] = db
            try:
                res = server.tool_calculate_craft("완제품")
            finally:
                del os.environ["MOBIMARKET_DB_PATH"]

        # 성공률 50%: 1개를 얻는 기대 재료비는 200이라 150에 사는 편이 낫다
        self.assertEqual(res["total_material_cost"], 200)
        self.assertEqual(res["expected_net_profit"], -65)
        self.assertEqual(res["craft_vs_buy"]["recommended_action"], "buy")
        self.assertEqual(res["craft_vs_buy"]["sell_materials_net_if_owned"], 180)


if __name__ == "__main__":
    unittest.main()
