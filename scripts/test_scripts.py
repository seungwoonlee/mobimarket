"""python -m unittest discover -s scripts -p "test_*.py" -v"""
import io
import json
import os
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing, redirect_stdout
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import export_bundled_seed
import export_market_json
import price_monitor


def _create_full_db(db_path: Path, recipes=(), snapshots=(), monitored=()) -> None:
    with closing(sqlite3.connect(db_path)) as conn, conn:
        conn.execute(
            "CREATE TABLE recipes (display_name, produced_per_craft, success_rate, critical_success_rate, ingredients_json)"
        )
        conn.execute(
            "CREATE TABLE monitored_items (item_name, group_name)"
        )
        conn.execute(
            "CREATE TABLE market_snapshots (id INTEGER PRIMARY KEY, item_name, rarity, star, season, min_unit_price, in_stock, scraped_at)"
        )
        if recipes:
            conn.executemany("INSERT INTO recipes VALUES (?, ?, ?, ?, ?)", recipes)
        if monitored:
            conn.executemany("INSERT INTO monitored_items VALUES (?, ?)", monitored)
        if snapshots:
            conn.executemany(
                "INSERT INTO market_snapshots (id, item_name, rarity, star, season, min_unit_price, in_stock, scraped_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                snapshots,
            )


class PriceMonitorTest(unittest.TestCase):
    def test_no_cooldown_update_when_all_channels_fail(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            db = tmp / "t.db"
            state_file = tmp / "alert_state.json"
            rules_file = tmp / "alert_rules.json"
            rules_file.write_text(
                json.dumps([{"item_name": "용비늘", "condition": "<=", "target_price": 1000, "cooldown_mins": 30}]),
                encoding="utf-8",
            )
            _create_full_db(
                db,
                snapshots=[(1, "용비늘", "전설", 0, 1, 500, 1, "2026-12-01 00:00:00")],
            )
            with (
                mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": str(db)}),
                mock.patch.object(price_monitor, "STATE_FILE", state_file),
                mock.patch.object(price_monitor, "DEFAULT_RULES_FILE", rules_file),
                mock.patch.object(price_monitor, "notify_home_assistant", return_value=False),
                mock.patch.object(price_monitor, "notify_discord", return_value=False),
                mock.patch.object(price_monitor, "notify_todoist", return_value=False),
            ):
                triggered = price_monitor.check_prices(dry_run=False)

            self.assertEqual(triggered, 0)
            self.assertFalse(state_file.exists())

    def test_out_of_stock_and_zero_price_ignored(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            db = tmp / "t.db"
            state_file = tmp / "alert_state.json"
            rules_file = tmp / "alert_rules.json"
            rules_file.write_text(
                json.dumps([
                    {"item_name": "품절아이템", "condition": "<=", "target_price": 1000, "cooldown_mins": 30},
                    {"item_name": "영원아이템", "condition": "<=", "target_price": 1000, "cooldown_mins": 30},
                ]),
                encoding="utf-8",
            )
            _create_full_db(
                db,
                snapshots=[
                    (1, "품절아이템", "일반", 0, 1, 100, 0, "2026-12-01 00:00:00"),
                    (2, "영원아이템", "일반", 0, 1, 0, 1, "2026-12-01 00:00:00"),
                ],
            )
            with (
                mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": str(db)}),
                mock.patch.object(price_monitor, "STATE_FILE", state_file),
                mock.patch.object(price_monitor, "DEFAULT_RULES_FILE", rules_file),
                mock.patch.object(price_monitor, "dispatch_all_notifications") as dispatch_mock,
            ):
                triggered = price_monitor.check_prices(dry_run=False)

            self.assertEqual(triggered, 0)
            dispatch_mock.assert_not_called()

    def test_unsupported_operator_warns_and_skips(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            db = tmp / "t.db"
            state_file = tmp / "alert_state.json"
            rules_file = tmp / "alert_rules.json"
            rules_file.write_text(
                json.dumps([{"item_name": "용비늘", "condition": "==", "target_price": 500, "cooldown_mins": 30}]),
                encoding="utf-8",
            )
            _create_full_db(
                db,
                snapshots=[(1, "용비늘", "전설", 0, 1, 500, 1, "2026-12-01 00:00:00")],
            )
            buf = io.StringIO()
            with (
                mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": str(db)}),
                mock.patch.object(price_monitor, "STATE_FILE", state_file),
                mock.patch.object(price_monitor, "DEFAULT_RULES_FILE", rules_file),
                redirect_stdout(buf),
            ):
                triggered = price_monitor.check_prices(dry_run=True)

            self.assertEqual(triggered, 0)
            self.assertIn("지원하지 않는 조건 연산자", buf.getvalue())

    def test_corrupted_state_file_backed_up_and_reset(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            state_file = tmp / "alert_state.json"
            state_file.write_text("{corrupted", encoding="utf-8")
            with mock.patch.object(price_monitor, "STATE_FILE", state_file):
                state = price_monitor.load_alert_state()

            self.assertEqual(state, {})
            bak_file = tmp / "alert_state.json.bak"
            self.assertTrue(bak_file.exists())
            self.assertEqual(bak_file.read_text(encoding="utf-8"), "{corrupted")


class ExportScriptsTest(unittest.TestCase):
    def test_export_market_json_filters_user_items_and_resets_owned(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            db = tmp / "t.db"
            out = tmp / "market_data.json"
            _create_full_db(
                db,
                recipes=[
                    ("테스트검", 1, 100.0, 0.0, json.dumps([{"DisplayName": "광석", "Required": 3, "Owned": 99}])),
                ],
                monitored=[
                    ("비공개템", "사용자 추가"),
                    ("공개템", "주요 재료"),
                ],
                snapshots=[
                    (1, "비공개템", "일반", 0, 1, 100, 1, "2026-12-01 00:00:00"),
                    (2, "비공개템ZZ", "일반", 0, 1, 120, 1, "2026-12-01 01:00:00"),
                    (3, "공개템", "희귀", 0, 1, 500, 1, "2026-12-02 00:00:00"),
                    (4, "공개템", "희귀", 0, 1, 200, 1, "2026-12-01 00:00:00"),
                ],
            )
            with mock.patch.dict(os.environ, {"MOBIMARKET_DB_PATH": str(db)}):
                export_market_json.export_data(str(out))

            data = json.loads(out.read_text(encoding="utf-8"))
            self.assertEqual([i["name"] for i in data["latest_items"]], ["공개템"])
            self.assertEqual(data["latest_items"][0]["price"], 500)
            self.assertEqual(list(data["history"].keys()), ["공개템"])
            self.assertEqual(data["recipes"][0]["ingredients"][0]["Owned"], 0)

    def test_export_bundled_seed_filters_user_zz_variants_and_resets_owned(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            db = tmp / "t.db"
            out = tmp / "bundled_seed.json"
            _create_full_db(
                db,
                recipes=[
                    ("테스트검", 1, 100.0, 0.0, json.dumps([{"DisplayName": "광석", "Required": 3, "Owned": 42}])),
                ],
                monitored=[
                    ("비공개템", "사용자 추가"),
                    (None, "사용자 추가"),
                    ("공개템", "주요 재료"),
                ],
                snapshots=[
                    (1, "비공개템", "일반", 0, 1, 100, 1, "2026-12-01 00:00:00"),
                    (2, "비공개템ZZ", "일반", 0, 1, 120, 1, "2026-12-01 01:00:00"),
                    (3, "공개템", "희귀", 0, 1, 300, 1, "2026-12-01 02:00:00"),
                ],
            )
            conn = sqlite3.connect(db)
            conn.execute("CREATE TABLE item_quantities (item_name TEXT, recorded_at TEXT, quantity INTEGER)")
            conn.executemany(
                "INSERT INTO item_quantities VALUES (?, ?, ?)",
                [
                    ("공개템", "2026-12-02 00:00:00", 7),
                    ("공개템", "2026-12-01 00:00:00", 50),
                    ("비공개템", "2026-12-02 00:00:00", 9),
                ],
            )
            conn.commit()
            conn.close()
            export_bundled_seed.export_bundled_seed(source_db=db, output_json=out)

            payload = json.loads(out.read_text(encoding="utf-8"))
            self.assertEqual(payload["quantities"], [["공개템", "2026-12-02 00:00:00", 7]])
            self.assertEqual([s[0] for s in payload["snapshots"]], ["공개템"])
            ings = json.loads(payload["recipes"][0]["ingredients_json"])
            self.assertEqual(ings[0]["Owned"], 0)


if __name__ == "__main__":
    unittest.main()
