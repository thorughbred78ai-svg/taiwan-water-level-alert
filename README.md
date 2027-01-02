# Taiwan Water-Level Alert — Levels and flood sensors, honestly labelled

> **Pain point:** Water-level data misleads when thresholds are unclear. This integrates WRA IoW levels, flood sensors and NCDR alerts — cannot-judge is never shown as safe.

[English](#english) | [繁體中文](#zh-tw)

**One-line install:** `git clone https://github.com/thorughbred78ai-svg/taiwan-water-level-alert && cd taiwan-water-level-alert && cargo run --release → http://127.0.0.1:8917`

![screenshot](docs/screenshot.png)

**Ecosystem:** [Taiwan GIS AI](https://github.com/thorughbred78ai-svg/taiwan-gis-ai) · [Gov Data MCP](https://github.com/thorughbred78ai-svg/taiwan-gov-data-mcp) · [Showcase](https://thorughbred78ai-svg.github.io/)

---

<a id="zh-tw"></a>

# 台灣水位警戒/淹水感測整合平台（taiwan-water-level-alert）

[繁體中文](#繁體中文) | [English](#english)

## 繁體中文

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE) [![Release](https://img.shields.io/github/v/release/thorughbred78ai-svg/taiwan-water-level-alert)](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert/releases) [![Rust](https://img.shields.io/badge/Rust-axum-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/) [![Taiwan Water Open Series](https://img.shields.io/badge/Taiwan%20Water-Open%20Series-0d6e9f)](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert)

![主畫面截圖 Screenshot](docs/screenshot.png)

**一行啟動 / Quick start：** `git clone https://github.com/thorughbred78ai-svg/taiwan-water-level-alert.git && cd taiwan-water-level-alert && cargo run --release`，然後開啟 <http://127.0.0.1:8917>。預編譯 binary（Linux x86_64）見 [Releases](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert/releases)。

創作者：HHHuang。授權：MIT（見 LICENSE）。無 header logo、無金鑰、無個人資料。

> **非官方警戒發布。** 本平台的示範門檻需主管機關核定；「無法判讀」不代表安全。防災決策以主管機關最新公告為準，緊急狀況撥打 119。程式/AI 輸出須經專業判斷，不得作為行政處分或正式警戒之唯一依據。

Rust axum 單一服務（綁 `127.0.0.1:8917`、前端內嵌、免金鑰），整合水利署 IoW 河川/區排水位即時測值與 NCDR 防災警戒，提供警戒分級判讀、地圖、趨勢、淹水感測匯入、訂閱規則示範與 CSV 匯出。

## 資料來源（2026-12-25 實測）

| 來源 | 上游 | 金鑰/會員 | 實測結果 | 本服務 API |
|---|---|---|---|---|
| 水利署 IoW 河川/區排水位 | `iot.wra.gov.tw/river/stations` | 免 | 200，全台 1,712 站、20 縣市，最新主測值 17:04，1 小時內新鮮約 1,445 站 | `GET /api/stations`、`/api/dashboard` |
| NCDR 即時防災警戒 | `alerts.ncdr.nat.gov.tw/RssAtomFeed.ashx` | 免 | 200，112 則 | `GET /api/ncdr` |
| 水利署 IoW 都市淹水感知器 | `iot.wra.gov.tw/uswg/stations` | **需會員** | **401，未串接**；不繞過登入/驗證、不假造感測值 | `GET /api/sources` 標示；淹水感測改匯入/示範 |

上游快取 10 分鐘；抓取失敗回舊快取並標 `stale`。IoW 河川/區排水位已含排水測站（站名含排水/區排者眾多），為目前免金鑰全國來源；上游**不含警戒水位欄位**，且測值混有相對水深（≤5 m）與絕對高程（>5 m）兩種基準。

## 警戒分級判讀（避免假安全）

- **匯入警戒值優先**（`basis=imported`）：以 CSV 匯入主管機關警戒值（`station_id,watch,warning,danger,source`），來源由匯入者註明；本平台不驗證其官方性，使用前請自行核對文件。
- **示範門檻**（`basis=demo`）：無匯入值且測值 ≤5 m（相對水深型）才套用可調整示範門檻（預設注意 1.5 m／警戒 2.5 m／危險 3.5 m，邊界值歸入較高等級）。明標示範、需主管機關核定，非官方警戒。
- **無法判讀**（`level=unknown`）：測值 >5 m（絕對高程型）且無匯入警戒值、無有效測值、測值逾 3 小時或無時間戳者，一律標無法判讀，不計入正常、不顯示為安全。2026-12-25 實測分級：正常 629、注意 59、警戒 30、危險 44、無法判讀 950（高程基準 702、無有效測值 206、逾 3 小時 42）。
- **趨勢**：以本機累積快照（快取更新時記錄，最多 72 點）與最新測值比較，變化 >0.05 m 為上升/下降，否則持平；資料不足標趨勢未知。

## 功能

- 儀表板：各等級站數、1 小時新鮮站數、最新測值時間、縣市彙總、最接近警戒門檻前 10 站、來源與限制聲明
- 地圖：MapLibre GL JS，OpenStreetMap／國土測繪中心 NLSC 電子地圖底圖，測站依等級著色（灰色＝無法判讀），點選詳情；座標缺失不硬放（`no_coordinates` 計數）
- 篩選：縣市／等級／關鍵字（站名、鄉鎮、流域、站號）；示範門檻即時調整
- 歷史趨勢：本機快照累積圖表（非官方歷史資料庫）；快照不足 2 點時提供標明示範的合成序列（虛線）
- **時間序列歷線 + 指標儀表板（v1.2.0）**：`/api/timeseries` 目錄（資料集 + 有歷線測站索引）與單站查詢（`/api/timeseries?station_id=`、`/api/timeseries.csv?station_id=`），歷線為本機累積之 IoW 即時快照（標期間/點數/最小/最大/平均/最新），異常值（sentinel -9999/-999998、≤-10 m、≥10000 m）排除並計數、不內插；無免金鑰官方歷史源，官方歷史與點數不足者標 `cannot_judge`，不假造。`/api/indicators` 指標：警戒分級/判讀依據統計、資料完整度與新鮮度、異常值計數、最接近警戒門檻站、最高測值站（跨相對水深/絕對高程基準排名標 `cannot_judge`）、匯入警戒值覆蓋率與官方警戒判讀（未全覆蓋標 `cannot_judge`，demo 分級不標安全、不冒充官方警戒）。UI 有「歷線／指標儀表板」分頁切換。
- 淹水感測：IoW 都市淹水感知器需會員未串接；提供 CSV/GeoJSON 匯入（個資欄位自動捨棄）與 6 站合成示範資料（明標示範），示範深度門檻注意 ≥0.1 m／警戒 ≥0.3 m／危險 ≥0.5 m，地圖同圖呈現
- 訂閱規則示範：本機 CRUD（縣市/測站/最低等級/通知方式示範）與本機測試比對；**主服務未實際推播**（Telegram 推播見 telegram/ 獨立範例）
- CSV 匯出：測站清單、警戒清單（注意以上）、單站趨勢
- 雙語介面：繁體中文／English 即時切換（localStorage `taiwan-water-level-alert-lang`）；測站等專有名詞維持原文
- 本機持久化：匯入門檻、淹水感測、訂閱規則、快照存 `STATE_DIR`（預設 `./data`）JSON，固定檔名、原子寫入、匯入 512 KB／2,000 列上限、個資欄位捨棄

## REST API

完整說明見 [docs/API.md](docs/API.md)。

```text
GET    /api/health
GET    /api/sources
GET    /api/dashboard?watch=1.5&warning=2.5&danger=3.5
GET    /api/stations?county=<縣市名稱>&level=warning&q=&limit=200&watch=&warning=&danger=
GET    /api/stations.geojson?county=&level=&q=&limit=5000
GET    /api/warning-stations?county=&limit=500
GET    /api/ncdr?q=&limit=100
GET    /api/trend?station_id=
GET    /api/timeseries                 # 目錄；?station_id= 單站歷線
GET    /api/timeseries.csv?station_id= # 歷線 CSV（別名 /api/export/timeseries.csv）
GET    /api/indicators?county=&q=&watch=&warning=&danger=
GET    /api/export/stations.csv | /api/export/warnings.csv | /api/export/trend.csv?station_id=
GET|POST|DELETE /api/thresholds        # 匯入官方警戒值 CSV（寫入）
GET|POST|DELETE /api/flood-sensors     # 淹水感測匯入/示範（寫入）
GET|POST /api/subscriptions            # 訂閱規則示範（寫入）
DELETE /api/subscriptions/{id}
POST   /api/subscriptions/test         # 本機測試比對，不推播
POST   /api/classify                   # 單值分級示範
```

寫入端點僅供本機使用；AI agent 調用寫入端點前需使用者確認。

## AI Agent / Skill / MCP

- [SKILL.md](SKILL.md)：agent 觸發條件、安裝啟動、API 表與 curl 範例、輸入輸出、限制與安全（雙語摘要）。
- [docs/API.md](docs/API.md)：依實際路由盤點的完整 API 文件。
- [mcp/README.md](mcp/README.md)：**本 repo 未內建 MCP server**，誠實標示現況，附建議 tool 映射與 HTTP-to-MCP wrapper 範例（未隨專案發布/測試）。

## Telegram Bot 範例

主服務本身不推播；[telegram/](telegram/) 提供獨立範例（純 Python 3 標準函式庫、零依賴）：Bot 指令查詢本機 API（/dashboard、/warnings、/county、/station、/ncdr、/health），以及訂閱推播範例（/subscribe，定期比對注意以上測站、同站同等級去重、升級再通知）。Token 只走環境變數 TELEGRAM_BOT_TOKEN（不入 repo），chat id 白名單 TELEGRAM_ALLOWED_CHAT_IDS，未授權 chat 一律拒絕。免 token 測試：python3 telegram/bot.py --dry-run（mock）；查真實本機 API：--check-api。詳見 [telegram/README.md](telegram/README.md)（雙語）。

## 建置與執行

需求：Rust toolchain、系統 `curl`（上游抓取子程序）。

```bash
cargo build --release
./target/release/taiwan-water-level-alert
# http://127.0.0.1:8917（PORT 可改埠；STATE_DIR 可改本機狀態目錄，預設 ./data）
cargo test
```

## systemd socket activation（閒置自動停）

程式支援 systemd socket activation（無額外依賴）：`taiwan-water-level-alert.socket` 常駐監聽 `127.0.0.1:8917`，第一個連線才喚醒 service（fd 3 傳入 listening socket）；閒置超過 `IDLE_TIMEOUT_SECS` 秒（unit 預設 600，設 0 停用）自行 exit 0，下次連線再喚醒。直接執行 binary 則照常自行 bind。unit 範例在 [`systemd/`](systemd/)（路徑為作者機器佈局，複製後請改 ExecStart / WorkingDirectory）：

```bash
cp systemd/taiwan-water-level-alert.service systemd/taiwan-water-level-alert.socket ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user disable --now taiwan-water-level-alert.service   # service 不要 enable
systemctl --user enable --now taiwan-water-level-alert.socket     # 只 enable socket
curl http://127.0.0.1:8917/api/health
```

## 記憶體分配器

全域分配器採 [mimalloc](https://github.com/microsoft/mimalloc)（feature `mimalloc`，預設啟用）；`cargo build --release --no-default-features` 可改回系統分配器。小型服務建議 `MIMALLOC_ARENA_EAGER_COMMIT=0` 與 `MIMALLOC_PURGE_DELAY=0` 降低閒置 RSS（systemd unit 已設定）。

## 限制

- 非官方警戒發布；示範門檻與淹水深度門檻均需主管機關核定，無法判讀不代表安全
- IoW 上游無警戒水位欄位、測值基準混雜（相對水深/絕對高程）；高程型測站需匯入官方警戒值才能判讀
- 都市淹水感知器需 IoW 會員，未串接；匯入/示範淹水資料非即時感測值
- 趨勢與歷線為本機快照累積，非官方歷史資料庫；服務閒置停止期間不累積，官方歷史判讀 `cannot_judge`
- 主服務訂閱規則僅示範、未接推播通道；推播見 telegram/ 獨立範例（需自備 Bot token 與白名單）
- 上游更新頻率與可用性由原機關決定；部分測站無即時測值
- 資料著作權歸原提供機關所有

## 相關專案

| 專案 | 說明 | 埠 |
|---|---|---|
| [taiwan-water-data](https://github.com/thorughbred78ai-svg/taiwan-water-data) | 台灣即時水情 API 整合 SDK | 8901 |
| [taiwan-flood-impact](https://github.com/thorughbred78ai-svg/taiwan-flood-impact) | 台灣洪水影響評估引擎 | 8907 |
| [taoyuan-impact](https://github.com/thorughbred78ai-svg/taoyuan-impact) | 桃園災害影響評估平台 | 8888 |
| [river-smart-platform](https://github.com/thorughbred78ai-svg/river-smart-platform) | 河川智慧平台 | 8900 |
| [taiwan-water-level-alert](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert) | 台灣水位警戒/淹水感測整合平台（本工具） | 8917 |

---

## English

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE) [![Release](https://img.shields.io/github/v/release/thorughbred78ai-svg/taiwan-water-level-alert)](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert/releases) [![Rust](https://img.shields.io/badge/Rust-axum-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/) [![Taiwan Water Open Series](https://img.shields.io/badge/Taiwan%20Water-Open%20Series-0d6e9f)](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert)

![Screenshot](docs/screenshot.png)

**Quick start:** `git clone https://github.com/thorughbred78ai-svg/taiwan-water-level-alert.git && cd taiwan-water-level-alert && cargo run --release`, then open <http://127.0.0.1:8917>. A prebuilt Linux x86_64 binary is on [Releases](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert/releases).

Creator: HHHuang. License: MIT OR Apache-2.0 (see LICENSE). No header logo, no keys, no personal data.

> **Not an official warning service.** Demo thresholds require authority approval; "Unknown" does not mean safe. Follow official announcements and call 119 in an emergency. Program/AI output requires professional judgment and must not be the sole basis for official decisions or warnings.

A single Rust axum service (bound to `127.0.0.1:8917`, front end embedded, no API key) integrating WRA IoW realtime river/drainage water levels and NCDR disaster alerts, with alert-level classification, a map, trends, flood-sensor import, demo subscription rules, and CSV export.

## Data sources (verified live, 2026-12-25)

| Source | Upstream | Key/membership | Verified result | This service |
|---|---|---|---|---|
| WRA IoW river/drainage level | `iot.wra.gov.tw/river/stations` | None | 200, 1,712 stations in 20 counties, latest primary value 17:04, about 1,445 fresh within 1 hour | `GET /api/stations`, `/api/dashboard` |
| NCDR realtime disaster alerts | `alerts.ncdr.nat.gov.tw/RssAtomFeed.ashx` | None | 200, 112 alerts | `GET /api/ncdr` |
| WRA IoW urban flood sensors | `iot.wra.gov.tw/uswg/stations` | **Membership** | **401, not connected**; no login bypass, no fabricated values | Marked in `GET /api/sources`; flood sensors via import/demo |

Upstream responses are cached for 10 minutes; on fetch failure the stale cache is returned and marked `stale`. The IoW river endpoint already includes drainage stations and is the current key-free nationwide source. Upstream provides **no alert-threshold fields**, and values mix relative-depth (<= 5 m) and absolute-elevation (> 5 m) datums.

## Alert classification (no false safety)

- **Imported thresholds first** (`basis=imported`): import authority alert levels by CSV (`station_id,watch,warning,danger,source`); the source is cited by the importer. This platform does not verify official status; check the document before use.
- **Demo thresholds** (`basis=demo`): applied only when no imported value exists and the reading is <= 5 m (relative-depth type). Adjustable; defaults Watch 1.5 m / Warning 2.5 m / Danger 3.5 m, with boundary values escalating to the higher level. Clearly a demo requiring authority approval, not an official warning.
- **Unknown** (`level=unknown`): elevation-datum readings (> 5 m) without imported thresholds, missing/invalid values, values older than 3 hours, or missing timestamps are Unknown, never counted as Normal and never shown as safe. Verified 2026-12-25: Normal 629, Watch 59, Warning 30, Danger 44, Unknown 950 (702 elevation datum, 206 no valid value, 42 stale over 3 hours).
- **Trend**: locally accumulated snapshots (recorded on cache refresh, max 72 points) compared with the latest value; changes over 0.05 m are Rising/Falling, otherwise Stable; insufficient data is Trend unknown.

## Features

- Dashboard: counts per level, fresh-within-1-hour count, latest measurement time, county summary, top 10 closest to the warning threshold, sources and limitations
- Map: MapLibre GL JS with OpenStreetMap / NLSC e-Map basemaps, stations colored by level (gray = Unknown), click for details; stations without coordinates are not placed (`no_coordinates` count)
- Filters: county / level / keyword (name, town, basin, station ID); adjustable demo thresholds
- Trend chart: locally accumulated snapshots (not an official history archive); with fewer than 2 snapshots a clearly flagged synthetic demo series is drawn dashed
- **Time-series history + indicator dashboard (v1.2.0)**: `/api/timeseries` catalog (datasets plus an index of stations with accumulated history) and per-station query (`/api/timeseries?station_id=`, `/api/timeseries.csv?station_id=`). The series is locally accumulated WRA IoW realtime snapshots with period/point count/min/max/mean/latest; anomalous values (sentinels -9999/-999998, <= -10 m, >= 10000 m) are excluded and counted, never interpolated. No key-free official history source is connected, so official history and stations with too few points are `cannot_judge`, never fabricated. `/api/indicators` reports alert-level and classification-basis counts, data completeness and freshness, anomaly counts, the station closest to the warning threshold, the highest-reading station (cross-datum ranking is `cannot_judge`), imported-threshold coverage, and official alert judgement (`cannot_judge` unless imported thresholds cover every station; demo levels are never shown as safe or as official warnings). The UI has History / Indicators tabs.
- Flood sensors: IoW urban flood sensors require membership and are not connected; CSV/GeoJSON import (personal-data columns dropped) plus 6 synthetic demo sensors (flagged as demo), demo depth thresholds Watch >= 0.1 m / Warning >= 0.3 m / Danger >= 0.5 m, shown on the same map
- Demo subscription rules: local CRUD (county / station / minimum level / demo channel) with local test matching; **no push from the main service** (see the standalone telegram/ example)
- CSV export: station list, warning list (Watch and above), single-station trend
- Bilingual UI: instant Traditional Chinese / English switching (localStorage `taiwan-water-level-alert-lang`); proper nouns such as station names stay in the original
- Local persistence: imported thresholds, flood sensors, subscription rules, and snapshots in `STATE_DIR` (default `./data`) as JSON, with fixed filenames, atomic writes, 512 KB / 2,000-row import caps, and personal-data column dropping

## REST API

See [docs/API.md](docs/API.md) for the full reference.

```text
GET    /api/health
GET    /api/sources
GET    /api/dashboard?watch=1.5&warning=2.5&danger=3.5
GET    /api/stations?county=&level=warning&q=&limit=200&watch=&warning=&danger=
GET    /api/stations.geojson?county=&level=&q=&limit=5000
GET    /api/warning-stations?county=&limit=500
GET    /api/ncdr?q=&limit=100
GET    /api/trend?station_id=
GET    /api/timeseries                 # catalog; ?station_id= per-station history
GET    /api/timeseries.csv?station_id= # history CSV (alias /api/export/timeseries.csv)
GET    /api/indicators?county=&q=&watch=&warning=&danger=
GET    /api/export/stations.csv | /api/export/warnings.csv | /api/export/trend.csv?station_id=
GET|POST|DELETE /api/thresholds        # import official alert levels CSV (write)
GET|POST|DELETE /api/flood-sensors     # flood-sensor import/demo (write)
GET|POST /api/subscriptions            # demo subscription rules (write)
DELETE /api/subscriptions/{id}
POST   /api/subscriptions/test         # local test match, no push
POST   /api/classify                   # single-value classification demo
```

Write endpoints are for local use; an AI agent must get user confirmation before calling them.

## AI Agent / Skill / MCP

- [SKILL.md](SKILL.md): agent triggers, install/run, API table with curl examples, input/output, limitations and safety (bilingual summary).
- [docs/API.md](docs/API.md): full API reference inventoried from the actual routes.
- [mcp/README.md](mcp/README.md): **this repo does not ship an MCP server**; it states the current state honestly, with a suggested tool mapping and an HTTP-to-MCP wrapper example (not shipped or tested with this project).

## Telegram Bot example

The main service itself does not push; [telegram/](telegram/) is a standalone example (Python 3 standard library only, zero dependencies): bot commands querying the local API (/dashboard, /warnings, /county, /station, /ncdr, /health) plus a subscription-push example (/subscribe, periodic matching of watch-and-above stations, same-level dedup, re-notify on escalation). The token comes only from the TELEGRAM_BOT_TOKEN environment variable (never in the repo), chats are restricted by the TELEGRAM_ALLOWED_CHAT_IDS whitelist, and unauthorized chats are refused. Token-free test: python3 telegram/bot.py --dry-run (mock); real local API: --check-api. See [telegram/README.md](telegram/README.md) (bilingual).

## Build and run

Requirements: Rust toolchain and system `curl` (upstream fetch subprocess).

```bash
cargo build --release
./target/release/taiwan-water-level-alert
# http://127.0.0.1:8917 (PORT overrides the port; STATE_DIR overrides the local state directory, default ./data)
cargo test
```

## systemd socket activation (idle auto-stop)

The program supports systemd socket activation with no extra dependencies: `taiwan-water-level-alert.socket` listens on `127.0.0.1:8917` and wakes the service on the first connection (listening socket passed as fd 3); after idling longer than `IDLE_TIMEOUT_SECS` (600 in the example unit; 0 disables) it exits with code 0 and is woken again by the next connection. Running the binary directly binds as usual. Example units are in [`systemd/`](systemd/) (paths reflect the author's machine; adjust ExecStart / WorkingDirectory after copying):

```bash
cp systemd/taiwan-water-level-alert.service systemd/taiwan-water-level-alert.socket ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user disable --now taiwan-water-level-alert.service   # do not enable the service
systemctl --user enable --now taiwan-water-level-alert.socket     # enable only the socket
curl http://127.0.0.1:8917/api/health
```

## Memory allocator

The global allocator is [mimalloc](https://github.com/microsoft/mimalloc) (feature `mimalloc`, on by default); `cargo build --release --no-default-features` reverts to the system allocator. For small services, `MIMALLOC_ARENA_EAGER_COMMIT=0` and `MIMALLOC_PURGE_DELAY=0` reduce idle RSS (already set in the systemd unit).

## Limitations

- Not an official warning service; demo thresholds and flood-depth thresholds require authority approval, and Unknown does not mean safe
- IoW upstream has no alert-threshold fields and mixes datums (relative depth / absolute elevation); elevation stations need imported official thresholds to be classified
- Urban flood sensors require IoW membership and are not connected; imported/demo flood data are not live sensor values
- Trends and history series are locally accumulated snapshots, not an official history archive; nothing accumulates while idle-stopped and official-history judgement is `cannot_judge`
- Main-service subscription rules are a demo with no push channel; see the standalone telegram/ example (bring your own bot token and whitelist)
- Upstream update frequency and availability are decided by the providing agencies; some stations have no realtime value
- Data copyright belongs to the providing agencies

## Related projects

| Project | Description | Port |
|---|---|---|
| [taiwan-water-data](https://github.com/thorughbred78ai-svg/taiwan-water-data) | Taiwan realtime water data API integration SDK | 8901 |
| [taiwan-flood-impact](https://github.com/thorughbred78ai-svg/taiwan-flood-impact) | Taiwan flood impact assessment engine | 8907 |
| [taoyuan-impact](https://github.com/thorughbred78ai-svg/taoyuan-impact) | Taoyuan disaster impact assessment platform | 8888 |
| [river-smart-platform](https://github.com/thorughbred78ai-svg/river-smart-platform) | River smart platform | 8900 |
| [taiwan-water-level-alert](https://github.com/thorughbred78ai-svg/taiwan-water-level-alert) | Taiwan water-level alert & flood-sensor platform (this tool) | 8917 |

## 地圖引擎 / Map engine

- 繁體中文：互動地圖使用 MapLibre GL JS 4.7.1 與 OpenFreeMap 向量圖磚（OpenStreetMap 資料）；NLSC 臺灣通用電子地圖與 WMS 疊圖仍可切換。縮放、拖曳、popup 與搜尋行為維持不變；無資料或無法判讀時不標示安全。
- English: Interactive maps use MapLibre GL JS 4.7.1 with OpenFreeMap vector tiles (OpenStreetMap data); NLSC e-Map raster and WMS overlays remain switchable. Zoom, pan, popups and search are preserved; missing or cannot-judge data is never shown as safe.

## Bind address / 綁定位址

By default the server binds `127.0.0.1` on its default port. Set `PORT` to change the port, or `BIND_ADDR=host:port` to override the full bind address (e.g. `BIND_ADDR=127.0.0.1:9000`). If the address is already in use, the program prints an error and exits non-zero. Binding a non-loopback address exposes the service to your network — do so only intentionally.

預設綁定 `127.0.0.1` 與預設埠。可用 `PORT` 改埠，或以 `BIND_ADDR=host:port` 覆寫完整綁定位址（例如 `BIND_ADDR=127.0.0.1:9000`）。位址已被占用時，程式會印出錯誤並以非零狀態退出。綁定非 loopback 位址會將服務暴露於網路，請僅在有意為之時使用。

---

## Offline behaviour / 離線行為

- 繁體中文：本機服務可離線啟動，但前端 CDN 資源與地圖圖磚需連網，離線時地圖可能空白、部分前端功能不可用；上游即時資料亦需連線至官方來源，斷網或來源失敗時資料無法更新、可能缺漏或過期，不得視為即時狀態或安全結論（無法判讀不等於安全）。本套未提供 service worker 離線快取。
- English: The local service starts offline, but CDN assets and map tiles need connectivity, so offline the map may be blank and some front-end features unavailable; upstream realtime data also requires reaching the official sources, and when the network or a source fails the data cannot update and may be missing or stale — never treat it as live state or a safety conclusion (cannot-judge is not safe). No service-worker offline cache is provided.

## Batch A flagship parity / 旗艦比照改版 (2026-12-31, unreleased / 未發布)

- 日夜主題：Primer 色票 + Linear 字體/圓角/陰影，右下角切換鈕（附加 CSS/JS，
  不改原版面結構與操作），localStorage `hhhuang-theme`，預設跟隨系統。
  Day/night Primer+Linear theme via additive CSS/JS; original layout/operations unchanged.
- 六語 UI（部分翻譯）：繁體中文/English/日本語/한국어/Français/Deutsch，
  僅 AI 狀態卡與主要文案；未譯內容維持繁中/英文並如實標示。README 另有
  ja/ko/fr/de 摘要存根（非全文）。Six-language UI is partial, labelled honestly.
- 本機 AI 狀態卡：`GET /api/ai/status`、`POST /api/ai/start|stop`（僅切換本服務
  AI 閘門，不啟停共用 Ollama）；負載/溫度自動降載（≥85°C 小模型、≥90°C 延後
  推論且不升級雲端）；讀不到負載/溫度 = `cannot_judge`，不代表閒置/安全。
  AI 輸出需專家最終判斷，不取代專業判斷。
- 證據/PMTiles 標示：`GET /api/evidence` 公布證據類別（observed/satellite/
  model/registry/statistics/cannot_judge）；本套為 GIS 相關，PMTiles 單檔圖磚尚未整合，明示 cannot_judge 不假造，既有圖層維持原狀。
- 離線行為：本機服務（127.0.0.1:8917）可離線啟動；CDN/圖磚/上游即時資料
  需連網，斷網時可能空白、缺漏或過期，不得視為即時或安全結論
  （cannot_judge ≠ 安全）。未提供 service worker（除非本套另有說明）。
  Offline: local service starts offline; CDN/tiles/upstream data need connectivity.
- 截圖：docs/screenshot.png 存在，但為改版前擷取、本批未重拍，日夜主題外觀以實機為準（缺口如實）。
- 授權/作者：MIT · HHHuang。無密鑰、無個資；金鑰一律由使用者本機填入。
