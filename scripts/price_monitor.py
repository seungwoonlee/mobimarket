#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
MobiMarket 가격 감시 및 3중 알림 스케줄러 (price_monitor.py)
- 목표가(상한선/하한선) 도달 시 디스코드 + Home Assistant 홈미니 + Todoist 3대 채널 동시 통지
- 품목별 30분 쿨다운 및 SQLite WAL 동시성 보호 적용
"""

import os
import sys
import json
import time
import sqlite3
import argparse
import tempfile
import urllib.parse
import urllib.request
from contextlib import closing
from pathlib import Path
from datetime import datetime

ROOT_DIR = Path(__file__).resolve().parent.parent

# 承雲 시스템 전역 규칙 상수
HA_BASE_URL = os.environ.get("HASS_URL", "http://192.168.0.2:8123")
HA_TOKEN = os.environ.get("HASS_TOKEN", "")
HA_SPEAKER_ENTITY = "media_player.home_mini_1"
HA_SPEAKER_VOLUME = 0.50  # 50% 볼륨
HA_TTS_ENTITY = os.environ.get("HA_TTS_ENTITY", "tts.google_translate_ko_kr")

DISCORD_WEBHOOK_URL = os.environ.get("DISCORD_WEBHOOK_URL", "")
TODOIST_API_TOKEN = os.environ.get("TODOIST_API_TOKEN", "")

STATE_FILE = ROOT_DIR / "data" / "alert_state.json"
DEFAULT_RULES_FILE = ROOT_DIR / "config" / "alert_rules.json"
SUPPORTED_CONDITIONS = {"<=", ">=", "<", ">"}


def strip_zz(name: str) -> str:
    """아이템명 끝의 ZZ 접미사를 반복 제거한다."""
    trimmed = name.strip()
    while trimmed.endswith("ZZ"):
        trimmed = trimmed[:-2]
    return trimmed


def get_zz_variants(name: str) -> list[str]:
    trimmed = name.strip()
    base = strip_zz(trimmed)
    return sorted({trimmed, base, base + "ZZ"})


def _is_valid_url(url: str, allowed_schemes: tuple[str, ...]) -> bool:
    try:
        parsed = urllib.parse.urlparse(url)
    except Exception:
        return False
    return parsed.scheme.lower() in allowed_schemes and bool(parsed.netloc)


def _atomic_write_json(target: Path, data) -> None:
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


def get_db_path() -> Path | None:
    env_path = os.environ.get("MOBIMARKET_DB_PATH")
    if env_path:
        p = Path(env_path)
        return p if p.exists() else None
    candidates = [
        ROOT_DIR / "data" / "mobi_market.db",
        ROOT_DIR / "target" / "release" / "mobi_market.db",
        ROOT_DIR / "target" / "debug" / "mobi_market.db",
        ROOT_DIR / "mobi_market.db",
        Path("data/mobi_market.db"),
        Path("target/release/mobi_market.db"),
        Path("target/debug/mobi_market.db"),
        Path("mobi_market.db"),
    ]
    for c in candidates:
        if c.exists():
            return c
    return None


def load_alert_rules() -> list:
    if DEFAULT_RULES_FILE.exists():
        try:
            with open(DEFAULT_RULES_FILE, "r", encoding="utf-8") as f:
                data = json.load(f)
            if isinstance(data, list):
                return data
            print(f"[WARN] 알림 규칙 파일 형식이 올바르지 않습니다(list 필요): {DEFAULT_RULES_FILE}")
        except Exception as e:
            print(f"[WARN] 알림 규칙 파일 읽기 실패: {e}")

    # 기본 모니터링 규칙
    return [
        {"item_name": "마력 깃든 용비늘", "condition": "<=", "target_price": 320000, "cooldown_mins": 30},
        {"item_name": "허상의 마력석", "condition": "<=", "target_price": 105, "cooldown_mins": 30},
        {"item_name": "포식의 마력석", "condition": "<=", "target_price": 115, "cooldown_mins": 30},
        {"item_name": "심해의 마력석", "condition": "<=", "target_price": 270, "cooldown_mins": 30},
    ]


def load_alert_state() -> dict:
    if STATE_FILE.exists():
        try:
            with open(STATE_FILE, "r", encoding="utf-8") as f:
                data = json.load(f)
            if not isinstance(data, dict):
                raise ValueError("상태 파일 최상위 구조가 dict가 아닙니다.")
            return data
        except Exception as e:
            bak_path = STATE_FILE.with_suffix(STATE_FILE.suffix + ".bak")
            try:
                os.replace(STATE_FILE, bak_path)
                print(f"[WARN] 알림 상태 파일 파싱 실패({e}). 손상 파일을 {bak_path}로 백업하고 초기화합니다.")
            except Exception as bak_err:
                print(f"[WARN] 알림 상태 파일 파싱 실패({e}) 및 백업 실패({bak_err}). 상태를 초기화합니다.")
            return {}
    return {}


def save_alert_state(state: dict):
    _atomic_write_json(STATE_FILE, state)


def notify_home_assistant(message: str, dry_run: bool = False) -> bool:
    """Home Assistant 홈미니 50% 볼륨 TTS 방송 (承雲 시스템 최우선)"""
    if dry_run:
        print(f"[HA 홈미니 방송 (Dry-Run)]: 볼륨 50% -> \"{message}\"")
        return True
    if not HA_TOKEN:
        print(f"[HA 홈미니 방송 (미설정)]: 볼륨 50% -> \"{message}\"")
        return False
    if not _is_valid_url(HA_BASE_URL, ("http", "https")):
        print(f"[HA 방송 실패]: 허용되지 않는 URL 스킴입니다 ({HA_BASE_URL})")
        return False

    base_url = HA_BASE_URL.rstrip("/")
    try:
        # 1. 볼륨 50% 설정
        vol_req = urllib.request.Request(
            f"{base_url}/api/services/media_player/volume_set",
            data=json.dumps({"entity_id": HA_SPEAKER_ENTITY, "volume_level": HA_SPEAKER_VOLUME}).encode("utf-8"),
            headers={"Authorization": f"Bearer {HA_TOKEN}", "Content-Type": "application/json"},
        )
        with urllib.request.urlopen(vol_req, timeout=5):
            pass

        # 2. TTS 메시지 방송
        tts_req = urllib.request.Request(
            f"{base_url}/api/services/tts/speak",
            data=json.dumps({
                "media_player_entity_id": HA_SPEAKER_ENTITY,
                "message": message,
                "entity_id": HA_TTS_ENTITY,
            }).encode("utf-8"),
            headers={"Authorization": f"Bearer {HA_TOKEN}", "Content-Type": "application/json"},
        )
        with urllib.request.urlopen(tts_req, timeout=5):
            pass
        print(f"[HA 홈미니 방송 완료]: {message}")
        return True
    except Exception as e:
        print(f"[HA 방송 실패]: {e}")
        return False


def notify_discord(message: str, dry_run: bool = False) -> bool:
    """디스코드 웹훅 알림"""
    if dry_run:
        print(f"[디스코드 알림 (Dry-Run)]: \"{message}\"")
        return True
    if not DISCORD_WEBHOOK_URL:
        print(f"[디스코드 알림 (미설정)]: \"{message}\"")
        return False
    if not _is_valid_url(DISCORD_WEBHOOK_URL, ("https",)):
        print(f"[디스코드 알림 실패]: HTTPS URL만 허용됩니다 ({DISCORD_WEBHOOK_URL})")
        return False

    try:
        payload = {
            "content": f"⚡ **[MobiMarket 시세 알림]**\n{message}",
            "allowed_mentions": {"parse": []},
        }
        req = urllib.request.Request(
            DISCORD_WEBHOOK_URL,
            data=json.dumps(payload).encode("utf-8"),
            headers={
                "Content-Type": "application/json",
                "User-Agent": "MobiMarket-PriceMonitor/1.3.3",
            },
        )
        with urllib.request.urlopen(req, timeout=5):
            pass
        print(f"[디스코드 알림 완료]: {message}")
        return True
    except Exception as e:
        print(f"[디스코드 알림 실패]: {e}")
        return False


def notify_todoist(content: str, dry_run: bool = False) -> bool:
    """Todoist 작업 추가"""
    if dry_run:
        print(f"[Todoist 태스크 등록 (Dry-Run)]: \"{content}\"")
        return True
    if not TODOIST_API_TOKEN:
        print(f"[Todoist 태스크 등록 (미설정)]: \"{content}\"")
        return False

    try:
        payload = {"content": f"[거래소 알림] {content}", "priority": 4}
        req = urllib.request.Request(
            "https://api.todoist.com/rest/v2/tasks",
            data=json.dumps(payload).encode("utf-8"),
            headers={"Authorization": f"Bearer {TODOIST_API_TOKEN}", "Content-Type": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=5):
            pass
        print(f"[Todoist 태스크 등록 완료]: {content}")
        return True
    except Exception as e:
        print(f"[Todoist 실패]: {e}")
        return False


def dispatch_all_notifications(title: str, message: str, dry_run: bool = False) -> bool:
    """3대 채널 동시 발송 (최소 1개 채널 이상 성공 시 True 반환)"""
    print(f"\n📢 [알림 트리거 발동] {title}")
    results = [
        notify_home_assistant(f"마비노기 거래소 알림. {message}", dry_run=dry_run),
        notify_discord(f"{title}\n{message}", dry_run=dry_run),
        notify_todoist(f"{title}: {message}", dry_run=dry_run),
    ]
    return any(results)


def check_prices(dry_run: bool = False) -> int:
    db_path = get_db_path()
    if db_path is None:
        print("[ERROR] MobiMarket SQLite DB 파일을 찾을 수 없습니다.")
        sys.exit(1)

    rules = load_alert_rules()
    state = load_alert_state()
    now_ts = time.time()
    triggered_count = 0

    db_uri = f"{db_path.resolve().as_uri()}?mode=ro"
    with closing(sqlite3.connect(db_uri, uri=True)) as conn:
        conn.execute("PRAGMA busy_timeout = 5000;")
        cur = conn.cursor()

        for rule in rules:
            item = rule["item_name"]
            cond = rule.get("condition", "<=")
            target = rule["target_price"]
            cooldown_secs = rule.get("cooldown_mins", 30) * 60

            if cond not in SUPPORTED_CONDITIONS:
                print(f"[WARN] 지원하지 않는 조건 연산자 '{cond}' (품목: {item}) - 규칙을 건너뜁니다.")
                continue

            variants = get_zz_variants(item)
            placeholders = ",".join("?" for _ in variants)
            cur.execute(
                f"""
                SELECT min_unit_price, in_stock, scraped_at
                FROM market_snapshots
                WHERE item_name IN ({placeholders})
                ORDER BY scraped_at DESC, id DESC LIMIT 1
                """,
                variants,
            )
            row = cur.fetchone()
            if not row:
                continue

            price, in_stock, scraped_at = row[0], bool(row[1]), row[2]

            if not in_stock or price is None or price <= 0:
                print(f"[제외] {item}: 재고 없음 또는 유효하지 않은 가격({price})으로 알림 매칭에서 제외합니다.")
                continue

            if cond == "<=":
                matched = price <= target
            elif cond == ">=":
                matched = price >= target
            elif cond == "<":
                matched = price < target
            else:
                matched = price > target

            if matched:
                last_alert_ts = state.get(item, {}).get("last_alert_ts", 0)
                if now_ts - last_alert_ts < cooldown_secs:
                    remaining = int((cooldown_secs - (now_ts - last_alert_ts)) / 60)
                    print(f"[쿨다운 유지] {item}: 현재가 {price:,} 데카 (남은 쿨다운: {remaining}분)")
                    continue

                title = f"🎯 {item} 목표가 달성!"
                msg = f"{item} 현재 최저가가 {price:,} 데카(목표: {target:,} 데카 {cond})에 도달했습니다. (수집시각: {scraped_at})"
                sent = dispatch_all_notifications(title, msg, dry_run=dry_run)

                if sent:
                    state[item] = {
                        "last_alert_ts": now_ts,
                        "price": price,
                        "time": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
                    }
                    triggered_count += 1
                else:
                    print(f"[WARN] {item}: 모든 알림 채널 발송 실패로 쿨다운을 갱신하지 않습니다.")
            else:
                print(f"[정상] {item}: 현재 {price:,} 데카 (목표 {target:,} 데카 {cond})")

    if not dry_run and triggered_count > 0:
        save_alert_state(state)

    print(f"\n[검사 완료] 총 {len(rules)}개 규칙 검사 완료, {triggered_count}개 알림 발송.")
    return triggered_count


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="MobiMarket 시세 감시 및 3중 알림 스케줄러")
    parser.add_argument("--dry-run", action="store_true", help="실제 외부 API 호출 없이 로컬 모의 알림 실행")
    parser.add_argument("--save-rules", action="store_true", help="기본 알림 규칙 JSON 생성")
    parser.add_argument("--force", action="store_true", help="--save-rules 사용 시 기존 파일 덮어쓰기 허용")
    args = parser.parse_args()

    if args.save_rules:
        if DEFAULT_RULES_FILE.exists() and not args.force:
            print(f"[ERROR] 규칙 파일이 이미 존재합니다: {DEFAULT_RULES_FILE} (덮어쓰려면 --force 옵션을 사용하세요.)")
            sys.exit(1)
        rules = load_alert_rules()
        _atomic_write_json(DEFAULT_RULES_FILE, rules)
        print(f"[OK] {DEFAULT_RULES_FILE}에 규칙이 저장되었습니다.")
        sys.exit(0)

    check_prices(dry_run=args.dry_run)
