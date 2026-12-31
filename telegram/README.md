# Telegram Bot 範例 / Telegram Bot Example — taiwan-water-level-alert

[繁體中文](#繁體中文) | [English](#english)

## 繁體中文

主服務（Rust，`127.0.0.1:8917`）本身**不推播**；本目錄是獨立的範例程式
[`bot.py`](bot.py)（純 Python 3 標準函式庫、零依賴），示範如何用 Telegram Bot
查詢本機 API，並把訂閱警戒推播給白名單 chat。創作者：HHHuang，MIT。

> **非官方警戒發布。** 示範門檻需主管機關核定；「無法判讀」不代表安全。
> 防災決策以主管機關最新公告為準，緊急狀況撥打 119。推播可能因主服務或
> 網路中斷而延遲/漏送，不得作為正式警戒之唯一依據。

### 指令

| 指令 | 說明 | 本機 API |
|---|---|---|
| `/start`、`/help` | 指令清單 | — |
| `/dashboard` | 全國儀表板彙總（各等級站數、最接近警戒前 5 站） | `GET /api/dashboard` |
| `/indicators` | 指標儀表板（完整度/新鮮度/異常計數/官方判讀，cannot_judge 非安全） | `GET /api/indicators` |
| `/warnings [縣市]` | 注意以上測站，例 `/warnings <縣市名稱>` | `GET /api/warning-stations` |
| `/county <縣市>` | 該縣市測站 | `GET /api/stations?county=` |
| `/station <關鍵字>` | 搜尋測站（站名/鄉鎮/流域/站號） | `GET /api/stations?q=` |
| `/ncdr` | NCDR 即時防災警戒前 5 則 | `GET /api/ncdr` |
| `/subscribe [縣市] [watch\|warning\|danger]` | 訂閱推播（預設全國、warning 以上） | 定期查 `/api/warning-stations` |
| `/unsubscribe`、`/subscriptions` | 取消／查看訂閱 | 本機 state 檔 |
| `/health` | 本機服務健康狀態 | `GET /api/health` |
| `/whoami` | 顯示自己的 chat id（供白名單設定，唯一免白名單指令） | — |

### 訂閱推播

- 背景執行緒每 `PUSH_POLL_INTERVAL_SECS` 秒（預設 300）查一次
  `/api/warning-stations?limit=500`，依每個 chat 的訂閱（縣市＋最低等級）比對。
- **去重**：同站同等級不重複推播；等級升級（watch→warning→danger）才再通知。
  已通知狀態存 `TELEGRAM_STATE_FILE`（預設 `./telegram-state.json`，已 gitignore）。
- 主服務閒置停止時（socket activation），推播檢查的 API 請求會喚醒它；
  若主服務未啟動，該輪檢查失敗並記錄，下輪重試。

### 安全：token 與白名單

- **Token 只走環境變數** `TELEGRAM_BOT_TOKEN`，絕不寫入 repo、程式碼或 log。
  範例格式見 [`.env.example`](.env.example)（僅佔位符）。
- **chat id 白名單** `TELEGRAM_ALLOWED_CHAT_IDS`（逗號分隔）：不在白名單的 chat
  除 `/whoami`（只回自己的 id）外一律拒絕。白名單未設定時程式直接拒絕啟動，
  避免誤開公開 bot。
- Bot 只呼叫本機唯讀 GET API，不呼叫任何寫入端點。

### 快速開始

1. 向 [@BotFather](https://t.me/BotFather) 用 `/newbot` 建立 bot，取得 token。
2. 先啟動主服務（repo 根目錄 `cargo run --release`，或已部署的 systemd socket）。
3. 設定環境變數並啟動（先隨意填自己的 chat id，或先跑起來傳 `/whoami` 取得 id
   後再改白名單重啟）：

```bash
export TELEGRAM_BOT_TOKEN='<BotFather 給的 token>'   # 只放環境變數，勿 commit
export TELEGRAM_ALLOWED_CHAT_IDS='123456789'          # 你的 chat id，可逗號分隔多人
# 可選：export WATER_LEVEL_API_BASE='http://127.0.0.1:8917'
# 可選：export PUSH_POLL_INTERVAL_SECS=300
python3 telegram/bot.py
```

長期運行可用 systemd user service（`EnvironmentFile=` 指向權限 600 的檔案，
勿把 token 寫進 unit 或 repo），或 tmux/screen。

### 測試（免 token）

```bash
python3 telegram/bot.py --dry-run    # mock API + mock Telegram：指令/白名單/訂閱/推播去重
python3 telegram/bot.py --check-api  # 查真實本機 API 並印出格式化回覆（不連 Telegram）
```

### 限制

- 範例等級：long polling、單機 state 檔、無 webhook、無多實例協調。
- 訂閱比對只看注意以上清單（`warning-stations`）；無法判讀（unknown）測站
  不會推播，也不代表安全。
- 推播內容含示範門檻判讀，非官方警戒；正式使用前需主管機關核定門檻並
  自行評估可靠度。

---

## English

The main service (Rust, `127.0.0.1:8917`) does **not** push notifications.
This directory is a standalone example, [`bot.py`](bot.py) (Python 3 standard
library only, zero dependencies), showing how a Telegram bot can query the
local API and push subscription alerts to whitelisted chats.
Creator: HHHuang, MIT.

> **Not an official warning service.** Demo thresholds require authority
> approval; "Unknown" does not mean safe. Follow official announcements and
> call 119 in an emergency. Pushes may be delayed or missed if the main
> service or network is down; never use them as the sole basis for warnings.

### Commands

| Command | Description | Local API |
|---|---|---|
| `/start`, `/help` | Command list | — |
| `/dashboard` | Nationwide summary (counts per level, top 5 closest to warning) | `GET /api/dashboard` |
| `/indicators` | Indicator dashboard (completeness/freshness/anomalies/official judgement; cannot_judge is not safe) | `GET /api/indicators` |
| `/warnings [county]` | Watch-and-above stations, e.g. `/warnings <county>` | `GET /api/warning-stations` |
| `/county <county>` | Stations in a county | `GET /api/stations?county=` |
| `/station <keyword>` | Search stations (name/town/basin/ID) | `GET /api/stations?q=` |
| `/ncdr` | Latest 5 NCDR disaster alerts | `GET /api/ncdr` |
| `/subscribe [county] [watch\|warning\|danger]` | Subscribe to pushes (default: nationwide, warning+) | polls `/api/warning-stations` |
| `/unsubscribe`, `/subscriptions` | Cancel / view subscription | local state file |
| `/health` | Local service health | `GET /api/health` |
| `/whoami` | Show your own chat id (for whitelist setup; the only command exempt from the whitelist) | — |

### Subscription push

- A background thread polls `/api/warning-stations?limit=500` every
  `PUSH_POLL_INTERVAL_SECS` seconds (default 300) and matches each chat's
  subscription (county + minimum level).
- **Deduplication:** a station is not re-pushed at the same level; it is
  re-notified only on escalation (watch→warning→danger). Notified state is
  kept in `TELEGRAM_STATE_FILE` (default `./telegram-state.json`, gitignored).
- With systemd socket activation, the poll request wakes the main service;
  if it is down, that round is logged and retried next interval.

### Security: token and whitelist

- **Token via environment variable only** (`TELEGRAM_BOT_TOKEN`); never commit
  it or log it. See [`.env.example`](.env.example) for placeholders.
- **Chat-id whitelist** `TELEGRAM_ALLOWED_CHAT_IDS` (comma-separated): chats
  not on it are refused everything except `/whoami` (which only echoes their
  own id). The bot refuses to start with an empty whitelist, so it cannot
  accidentally become a public bot.
- The bot only calls local read-only GET endpoints, never write endpoints.

### Quick start

1. Create a bot with [@BotFather](https://t.me/BotFather) (`/newbot`) and get the token.
2. Start the main service first (`cargo run --release` in the repo root, or the deployed systemd socket).
3. Set the environment and run (send `/whoami` to learn your chat id, then
   update the whitelist and restart if needed):

```bash
export TELEGRAM_BOT_TOKEN='<token from BotFather>'  # env only, never commit
export TELEGRAM_ALLOWED_CHAT_IDS='123456789'         # your chat id, comma-separated
# optional: export WATER_LEVEL_API_BASE='http://127.0.0.1:8917'
# optional: export PUSH_POLL_INTERVAL_SECS=300
python3 telegram/bot.py
```

For long-running use, run it as a systemd user service with
`EnvironmentFile=` pointing to a mode-600 file (never put the token in the
unit or the repo), or under tmux/screen.

### Tests (no token needed)

```bash
python3 telegram/bot.py --dry-run    # mock API + mock Telegram: commands/whitelist/subscribe/push dedup
python3 telegram/bot.py --check-api  # query the real local API, print formatted replies (no Telegram)
```

### Limitations

- Example grade: long polling, single-host state file, no webhook, no
  multi-instance coordination.
- Subscription matching only sees the watch-and-above list
  (`warning-stations`); Unknown stations are never pushed and are not safe.
- Pushes carry demo-threshold classification, not official warnings;
  production use needs authority-approved thresholds and your own
  reliability assessment.
