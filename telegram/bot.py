#!/usr/bin/env python3
"""Telegram bot example for taiwan-water-level-alert (stdlib only, no deps).

Queries the local service API (default http://127.0.0.1:8917) and can push
subscription alerts to whitelisted chats. This is an example, not part of
the main Rust service and not an official warning channel.

Environment variables (never commit real values):
  TELEGRAM_BOT_TOKEN        Bot token from @BotFather (required, real mode)
  TELEGRAM_ALLOWED_CHAT_IDS Comma-separated chat id whitelist (required,
                            real mode; empty means deny everyone)
  WATER_LEVEL_API_BASE      Local API base, default http://127.0.0.1:8917
  TELEGRAM_STATE_FILE       Subscriptions/dedup state JSON,
                            default ./telegram-state.json (gitignored)
  PUSH_POLL_INTERVAL_SECS   Subscription check interval, default 300

Usage:
  python3 telegram/bot.py              # real long-polling bot
  python3 telegram/bot.py --dry-run    # mock API + mock Telegram, no token
  python3 telegram/bot.py --check-api  # query the real local API, print only
"""
import json
import os
import sys
import threading
import time
import urllib.parse
import urllib.request

API_BASE = os.environ.get("WATER_LEVEL_API_BASE", "http://127.0.0.1:8917").rstrip("/")
STATE_FILE = os.environ.get("TELEGRAM_STATE_FILE", "telegram-state.json")
POLL_INTERVAL = int(os.environ.get("PUSH_POLL_INTERVAL_SECS", "300"))
LEVEL_RANK = {"normal": 0, "watch": 1, "warning": 2, "danger": 3}
LEVEL_ZH = {"normal": "正常", "watch": "注意", "warning": "警戒",
            "danger": "危險", "unknown": "無法判讀"}
DISCLAIMER = ("⚠️ 非官方警戒：示範門檻需主管機關核定，無法判讀不代表安全；"
              "以主管機關公告為準，緊急狀況撥打 119。")


# ---------- local API client ----------
def api_get(path, params=None):
    url = API_BASE + path
    if params:
        url += "?" + urllib.parse.urlencode(params)
    with urllib.request.urlopen(url, timeout=15) as resp:
        return json.loads(resp.read().decode("utf-8"))


# ---------- formatting ----------
def fmt_station(s):
    value = s.get("value_m")
    value_txt = f"{value:.2f} m" if isinstance(value, (int, float)) else "無測值"
    basis = {"demo": "示範門檻", "imported": "匯入警戒值"}.get(s.get("level_basis"), "")
    return (f"• {s.get('name', '?')}（{s.get('county_short', '')}{s.get('town', '')}）"
            f" {value_txt}｜{LEVEL_ZH.get(s.get('level'), s.get('level'))}"
            f"{'（' + basis + '）' if basis else ''}｜{s.get('timestamp') or '無時間戳'}")


def fmt_dashboard(d):
    c = d.get("counts", {})
    lines = [
        "🌊 台灣水位警戒儀表板",
        f"測站總數 {d.get('total')}｜1 小時內新鮮 {d.get('fresh_1h')}"
        f"｜最新測值 {d.get('latest_timestamp')}",
        f"正常 {c.get('normal')}｜注意 {c.get('watch')}｜警戒 {c.get('warning')}"
        f"｜危險 {c.get('danger')}｜無法判讀 {c.get('unknown')}",
    ]
    top = d.get("top_closest_to_warning") or []
    if top:
        lines.append("最接近警戒門檻：")
        lines += [fmt_station(s) for s in top[:5]]
    if d.get("stale"):
        lines.append("（上游資料為快取 stale，請留意時間）")
    lines.append(DISCLAIMER)
    return "\n".join(lines)


def fmt_indicators(d):
    lv = d.get("levels", {})
    comp = d.get("completeness", {})
    fresh = d.get("freshness", {})
    anom = d.get("anomalies", {})
    lines = [
        "📊 水位指標儀表板",
        f"測站 {d.get('total_stations')}｜完整度 {comp.get('with_value_pct')}%"
        f"｜1 小時新鮮 {fresh.get('fresh_1h_pct')}%",
        f"正常 {lv.get('normal')}｜注意 {lv.get('watch')}｜警戒 {lv.get('warning')}"
        f"｜危險 {lv.get('danger')}｜無法判讀 {lv.get('unknown')}",
        f"排除異常測值 {anom.get('excluded_sentinel_or_extreme_measurements')}"
        f"｜可疑現值 {anom.get('suspect_current_values')}",
        f"官方警戒判讀：{d.get('official_alert_judgement')}"
        "（cannot_judge 時 demo 分級非官方、非安全）",
    ]
    hr = d.get("highest_ratio_to_warning")
    if hr:
        lines.append("最接近警戒門檻：" + fmt_station(hr))
    lines.append(DISCLAIMER)
    return "\n".join(lines)


def fmt_stations(title, data, limit=10):
    stations = data.get("stations", [])
    lines = [f"{title}（共 {data.get('total', len(stations))} 站，顯示 {min(limit, len(stations))}）"]
    lines += [fmt_station(s) for s in stations[:limit]] or ["（無符合測站）"]
    if data.get("stale"):
        lines.append("（上游資料為快取 stale）")
    lines.append(DISCLAIMER)
    return "\n".join(lines)


def fmt_ncdr(data, limit=5):
    lines = [f"📢 NCDR 即時防災警戒（共 {data.get('total', 0)} 則，顯示 {limit}）"]
    for a in data.get("alerts", [])[:limit]:
        lines.append(f"• {a.get('title', '?')}（{a.get('agency', '')}，{a.get('updated', '')}）")
        if a.get("link"):
            lines.append(f"  {a['link']}")
    lines.append(DISCLAIMER)
    return "\n".join(lines)


HELP = """🌊 台灣水位警戒 Bot（範例，非官方警戒）
/dashboard — 全國儀表板彙總
/indicators — 指標儀表板（完整度/異常/官方判讀）
/warnings [縣市] — 注意以上測站（例：/warnings 桃園市）
/county <縣市> — 該縣市測站（例：/county 桃園市）
/station <關鍵字> — 搜尋測站（站名/鄉鎮/流域/站號）
/ncdr — NCDR 即時防災警戒
/subscribe [縣市] [watch|warning|danger] — 訂閱推播（預設全國、warning 以上）
/unsubscribe — 取消訂閱
/subscriptions — 查看我的訂閱
/health — 本機服務健康狀態
/whoami — 顯示你的 chat id（供白名單設定）
""" + DISCLAIMER


# ---------- state (subscriptions + push dedup) ----------
class State:
    def __init__(self, path):
        self.path = path
        self.lock = threading.Lock()
        self.data = {"offset": 0, "subscriptions": {}, "notified": {}}
        try:
            with open(path, encoding="utf-8") as f:
                self.data.update(json.load(f))
        except (OSError, ValueError):
            pass

    def save(self):
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.data, f, ensure_ascii=False)
        os.replace(tmp, self.path)


# ---------- command handling (transport-agnostic, unit-testable) ----------
class Bot:
    def __init__(self, allowed_chat_ids, state, api=api_get):
        self.allowed = set(allowed_chat_ids)
        self.state = state
        self.api = api

    def handle(self, chat_id, text):
        """Return reply text, or None to stay silent."""
        text = (text or "").strip()
        if not text.startswith("/"):
            return None
        parts = text.split()
        cmd = parts[0].split("@")[0].lower()
        args = parts[1:]
        if cmd == "/whoami":  # safe: only echoes the sender's own id
            ok = chat_id in self.allowed
            return f"你的 chat id：{chat_id}（{'已在白名單' if ok else '未在白名單，請管理員加入 TELEGRAM_ALLOWED_CHAT_IDS'}）"
        if chat_id not in self.allowed:
            return "⛔ 未授權：此 chat 不在白名單。傳 /whoami 取得 chat id 後請管理員加入。"
        try:
            return self._dispatch(chat_id, cmd, args)
        except Exception as exc:  # local API down etc.; never leak token here
            return f"⚠️ 查詢本機 API 失敗（{API_BASE}）：{type(exc).__name__}。請確認主服務已啟動。"

    def _dispatch(self, chat_id, cmd, args):
        if cmd in ("/start", "/help"):
            return HELP
        if cmd == "/health":
            h = self.api("/api/health")
            return f"✅ {h.get('service')} v{h.get('version')} status={h.get('status')}"
        if cmd == "/dashboard":
            return fmt_dashboard(self.api("/api/dashboard"))
        if cmd == "/indicators":
            return fmt_indicators(self.api("/api/indicators"))
        if cmd == "/warnings":
            params = {"limit": 10}
            if args:
                params["county"] = args[0]
            return fmt_stations("⚠️ 注意以上測站", self.api("/api/warning-stations", params))
        if cmd == "/county":
            if not args:
                return "用法：/county <縣市>，例：/county 桃園市"
            return fmt_stations(f"📍 {args[0]}測站",
                                self.api("/api/stations", {"county": args[0], "limit": 10}))
        if cmd == "/station":
            if not args:
                return "用法：/station <關鍵字>，例：/station 五堵"
            return fmt_stations(f"🔎 「{args[0]}」搜尋結果",
                                self.api("/api/stations", {"q": args[0], "limit": 10}))
        if cmd == "/ncdr":
            return fmt_ncdr(self.api("/api/ncdr", {"limit": 5}))
        if cmd == "/subscribe":
            county, min_level = "", "warning"
            for a in args:
                if a.lower() in LEVEL_RANK and a.lower() != "normal":
                    min_level = a.lower()
                else:
                    county = a
            with self.state.lock:
                self.state.data["subscriptions"][str(chat_id)] = {
                    "county": county, "min_level": min_level}
                self.state.save()
            return (f"✅ 已訂閱推播：{county or '全國'}、{LEVEL_ZH[min_level]}（{min_level}）以上，"
                    f"每 {POLL_INTERVAL} 秒檢查一次，同站同等級不重複推播，升級才再通知。")
        if cmd == "/unsubscribe":
            with self.state.lock:
                removed = self.state.data["subscriptions"].pop(str(chat_id), None)
                self.state.data["notified"].pop(str(chat_id), None)
                self.state.save()
            return "✅ 已取消訂閱。" if removed else "你目前沒有訂閱。"
        if cmd == "/subscriptions":
            sub = self.state.data["subscriptions"].get(str(chat_id))
            if not sub:
                return "你目前沒有訂閱。用 /subscribe [縣市] [等級] 訂閱。"
            return f"你的訂閱：{sub['county'] or '全國'}、{LEVEL_ZH[sub['min_level']]}（{sub['min_level']}）以上。"
        return "未知指令，傳 /help 看清單。"

    def check_subscriptions(self, send):
        """One push round: notify subscribers about new/escalated stations.

        send(chat_id, text) delivers a message. Returns number sent.
        Dedup: a station is re-notified only when its level rank rises
        above the last notified rank for that chat.
        """
        subs = dict(self.state.data["subscriptions"])
        if not subs:
            return 0
        data = self.api("/api/warning-stations", {"limit": 500})
        stations = data.get("stations", [])
        sent = 0
        with self.state.lock:
            for chat_key, sub in subs.items():
                min_rank = LEVEL_RANK[sub["min_level"]]
                notified = self.state.data["notified"].setdefault(chat_key, {})
                fresh = []
                for s in stations:
                    rank = LEVEL_RANK.get(s.get("level"), -1)
                    if rank < min_rank:
                        continue
                    if sub["county"] and sub["county"] not in (
                            s.get("county_short", ""), s.get("county", "")):
                        continue
                    if notified.get(s["station_id"], -1) >= rank:
                        continue
                    notified[s["station_id"]] = rank
                    fresh.append(s)
                if fresh:
                    text = fmt_stations(
                        f"🔔 訂閱推播：{sub['county'] or '全國'} "
                        f"{LEVEL_ZH[sub['min_level']]}以上新增/升級",
                        {"total": len(fresh), "stations": fresh}, limit=10)
                    send(int(chat_key), text)
                    sent += 1
            self.state.save()
        return sent


# ---------- Telegram transport (real mode) ----------
class Telegram:
    def __init__(self, token):
        self.base = f"https://api.telegram.org/bot{token}"

    def call(self, method, payload, timeout=35):
        req = urllib.request.Request(
            f"{self.base}/{method}",
            data=json.dumps(payload).encode("utf-8"),
            headers={"content-type": "application/json"})
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def send(self, chat_id, text):
        self.call("sendMessage", {"chat_id": chat_id, "text": text[:4000]},
                  timeout=15)


def run_real():
    token = os.environ.get("TELEGRAM_BOT_TOKEN", "")
    allowed = [int(x) for x in
               os.environ.get("TELEGRAM_ALLOWED_CHAT_IDS", "").split(",") if x.strip()]
    if not token:
        sys.exit("TELEGRAM_BOT_TOKEN 未設定（請用環境變數，勿寫入 repo）。")
    if not allowed:
        sys.exit("TELEGRAM_ALLOWED_CHAT_IDS 未設定：白名單為空將拒絕所有人，先設定再啟動。")
    tg = Telegram(token)
    state = State(STATE_FILE)
    bot = Bot(allowed, state)
    print(f"bot started; api={API_BASE}; whitelist={len(allowed)} chat(s); "
          f"push interval={POLL_INTERVAL}s", flush=True)

    def pusher():
        while True:
            try:
                n = bot.check_subscriptions(tg.send)
                if n:
                    print(f"push sent to {n} chat(s)", flush=True)
            except Exception as exc:
                print(f"push check failed: {type(exc).__name__}", flush=True)
            time.sleep(POLL_INTERVAL)

    threading.Thread(target=pusher, daemon=True).start()
    while True:
        try:
            updates = tg.call("getUpdates", {
                "offset": state.data["offset"], "timeout": 30,
                "allowed_updates": ["message"]}).get("result", [])
        except Exception as exc:
            print(f"getUpdates failed: {type(exc).__name__}; retry in 5s", flush=True)
            time.sleep(5)
            continue
        for u in updates:
            state.data["offset"] = u["update_id"] + 1
            msg = u.get("message") or {}
            chat_id = (msg.get("chat") or {}).get("id")
            if chat_id is None:
                continue
            reply = bot.handle(chat_id, msg.get("text", ""))
            if reply:
                try:
                    tg.send(chat_id, reply)
                except Exception as exc:
                    print(f"sendMessage failed: {type(exc).__name__}", flush=True)
        with state.lock:
            state.save()


# ---------- dry-run / mock ----------
MOCK_STATION = {
    "station_id": "MOCK001", "name": "示範站", "county": "臺灣省桃園市",
    "county_short": "桃園市", "town": "中壢區", "value_m": 2.8,
    "level": "warning", "level_basis": "demo",
    "timestamp": "2026-12-25T18:00:00+08:00"}


def mock_api(path, params=None):
    if path == "/api/health":
        return {"service": "taiwan-water-level-alert", "status": "ok", "version": "1.0.0"}
    if path == "/api/dashboard":
        return {"total": 1712, "fresh_1h": 1445,
                "latest_timestamp": "2026-12-25T18:00:00+08:00",
                "counts": {"normal": 629, "watch": 59, "warning": 30,
                           "danger": 44, "unknown": 950},
                "top_closest_to_warning": [MOCK_STATION], "stale": False}
    if path == "/api/indicators":
        return {"total_stations": 1712,
                "levels": {"normal": 629, "watch": 59, "warning": 30,
                           "danger": 44, "unknown": 950},
                "completeness": {"with_value_pct": 88.0},
                "freshness": {"fresh_1h_pct": 84.4},
                "anomalies": {"excluded_sentinel_or_extreme_measurements": 11,
                              "suspect_current_values": 3},
                "official_alert_judgement": "cannot_judge",
                "highest_ratio_to_warning": MOCK_STATION}
    if path in ("/api/warning-stations", "/api/stations"):
        return {"total": 1, "returned": 1, "stations": [MOCK_STATION], "stale": False}
    if path == "/api/ncdr":
        return {"total": 1, "alerts": [{"title": "示範警戒", "agency": "示範機關",
                                        "updated": "2026-12-25T18:00:00+08:00", "link": ""}]}
    raise ValueError(f"unexpected mock path {path}")


def dry_run():
    """Mock Telegram + mock API: no token, no network, asserts behaviour."""
    import tempfile
    state = State(os.path.join(tempfile.mkdtemp(), "state.json"))
    bot = Bot([111], state, api=mock_api)
    sent = []
    cases = [
        (111, "/help"), (111, "/health"), (111, "/dashboard"), (111, "/indicators"),
        (111, "/warnings 桃園市"), (111, "/county 桃園市"),
        (111, "/station 示範"), (111, "/ncdr"),
        (999, "/dashboard"),          # not whitelisted -> denied
        (999, "/whoami"),             # own id echo allowed
        (111, "/subscribe 桃園市 warning"), (111, "/subscriptions"),
    ]
    for chat_id, text in cases:
        reply = bot.handle(chat_id, text)
        assert reply, f"no reply for {text}"
        print(f"--- chat {chat_id} {text}\n{reply}\n")
    assert "未授權" in bot.handle(999, "/dashboard")
    n1 = bot.check_subscriptions(lambda cid, txt: sent.append((cid, txt)))
    n2 = bot.check_subscriptions(lambda cid, txt: sent.append((cid, txt)))
    assert n1 == 1 and n2 == 0, f"dedup failed: {n1}, {n2}"
    print(f"--- push round 1 sent={n1}, round 2 sent={n2} (dedup ok)\n{sent[0][1]}\n")
    print(bot.handle(111, "/unsubscribe"))
    print("DRY-RUN OK: commands, whitelist, subscribe, push dedup all passed.")


def check_api():
    """Query the real local API and print formatted replies (no Telegram)."""
    bot = Bot([0], State(os.devnull))
    for cmd in ("/health", "/dashboard", "/indicators", "/warnings", "/ncdr"):
        print(f"--- {cmd}\n{bot.handle(0, cmd)}\n")


if __name__ == "__main__":
    if "--dry-run" in sys.argv:
        dry_run()
    elif "--check-api" in sys.argv:
        check_api()
    else:
        run_real()
