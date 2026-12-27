---
name: taiwan-water-level-alert
description: "Taiwan water-level alert and flood-sensor platform: WRA IoW river/drainage levels with demo/imported alert thresholds (unknown is not safe), NCDR alerts, flood-sensor CSV/GeoJSON import (IoW urban flood sensors require membership, not connected), demo subscription rules, CSV export. 使用者要查台灣河川/排水水位警戒分級、淹水感測、NCDR警戒、水位趨勢或匯出警戒清單時。Use for Taiwan river/drainage water-level alert levels, flood sensors, NCDR alerts, level trends, or warning-list export."
---

# 台灣水位警戒/淹水感測整合平台（taiwan-water-level-alert）

**Taiwan Water-Level Alert & Flood-Sensor Platform** · Creator: HHHuang · License: MIT · Repo: https://github.com/thorughbred78ai-svg/taiwan-water-level-alert

## 用途與觸發時機 / Purpose & when to use

整合水利署 IoW 河川/區排水位（免金鑰，2026-12-25 實測 1,712 站）與 NCDR 警戒（112 則），做警戒分級判讀（匯入官方值優先、示範門檻、無法判讀不代表安全）、地圖、趨勢、淹水感測匯入、訂閱規則示範與 CSV 匯出。都市淹水感知器需 IoW 會員（實測 401），未串接、不假造。

觸發：使用者要查台灣河川/排水水位是否達警戒、某縣市水位站等級、淹水感測、NCDR 防災警戒、水位趨勢、匯出測站/警戒清單。Use for Taiwan water-level alert levels, county station levels, flood sensors, NCDR alerts, trends, and CSV export.

## 安裝與啟動 / Install & run

```bash
git clone https://github.com/thorughbred78ai-svg/taiwan-water-level-alert.git
cd taiwan-water-level-alert
cargo run --release   # http://127.0.0.1:8917
# 或下載 GitHub Releases 的 Linux x86_64 binary 直接執行
curl http://127.0.0.1:8917/api/health   # 先確認服務已啟動
```

環境變數 / Environment: `PORT`（預設 8917）、`IDLE_TIMEOUT_SECS`（預設 600，0 停用）、`STATE_DIR`（預設 `./data`，本機狀態 JSON）。需求：Rust toolchain 與系統 `curl`。

服務僅綁 `127.0.0.1:8917`、無登入、無金鑰。Agent 呼叫前先打健康檢查；連不上先啟動服務（或確認 socket activation），不要假造結果。Health-check first; never fabricate results if the service is down.

## API 端點 / API endpoints

完整說明見 [docs/API.md](docs/API.md)；MCP 包裝方式見 [mcp/README.md](mcp/README.md)（本 repo 未內建 MCP server，以 HTTP 呼叫為準）。

| 方法 Method | 路徑 Path | 說明 Description | 輸入 Input | 輸出 Output |
|---|---|---|---|---|
| GET | `/` | 儀表板 Dashboard | - | HTML（雙語） |
| GET | `/api/health` | 健康檢查 | - | JSON |
| GET | `/api/sources` | 來源狀態（含淹水感測需會員標示） | - | JSON sources[] |
| GET | `/api/dashboard` | 各等級站數/縣市彙總/最接近警戒 | `watch,warning,danger`（示範門檻） | JSON counts/counties/top_closest_to_warning |
| GET | `/api/stations` | 測站清單與分級 | `county,q,level,limit`,門檻參數 | JSON stations[]（level/level_basis/trend） |
| GET | `/api/stations.geojson` | 測站 GeoJSON | 同上 | FeatureCollection |
| GET | `/api/warning-stations` | 警戒清單（注意以上） | `county,q,limit`,門檻參數 | JSON stations[] |
| GET | `/api/ncdr` | NCDR 即時防災警戒 | `q,limit` | JSON alerts[] |
| GET | `/api/trend` | 單站趨勢（本機快照；不足時示範序列） | `station_id` | JSON points/demo_series/trend |
| GET | `/api/timeseries` | 歷線目錄（資料集+有歷線測站索引）；加 `station_id` 查單站歷線（本機累積快照，異常排除計數，不足 2 點 `cannot_judge`） | `station_id,county,q,limit` | JSON datasets/series_index 或 points/stats/status |
| GET | `/api/timeseries.csv` | 單站歷線 CSV（別名 `/api/export/timeseries.csv`） | `station_id` | CSV |
| GET | `/api/indicators` | 指標儀表板（分級/依據統計、完整度/新鮮度、異常計數、最接近警戒站、最高測值站跨基準 `cannot_judge`、官方判讀） | `county,q`,門檻參數 | JSON levels/completeness/freshness/anomalies/official_alert_judgement |
| GET | `/api/export/stations.csv` | 測站 CSV | `county,q,level`,門檻參數 | CSV |
| GET | `/api/export/warnings.csv` | 警戒清單 CSV | `county,q`,門檻參數 | CSV |
| GET | `/api/export/trend.csv` | 趨勢 CSV | `station_id` | CSV |
| GET/POST/DELETE | `/api/thresholds` | 匯入官方警戒值 CSV（寫入需確認） | POST `{"content":"station_id,watch,warning,danger,source\n..."}` | JSON imported/total |
| GET/POST/DELETE | `/api/flood-sensors` | 淹水感測匯入/示範（寫入需確認） | POST `{"demo":true}` 或 `{"format":"csv\|geojson","content":"..."}` | JSON imported/total |
| GET/POST | `/api/subscriptions` | 訂閱規則示範（寫入需確認，不推播） | POST `{county,station_id,min_level,channel}` | JSON subscription |
| DELETE | `/api/subscriptions/{id}` | 刪除訂閱規則（寫入需確認） | path id | JSON removed |
| POST | `/api/subscriptions/test` | 本機測試比對（不推播） | 門檻參數 | JSON results[] |
| POST | `/api/classify` | 單值分級示範 | `{"value_m":2.6}` | JSON level/level_basis |

## curl 範例 / Examples

```bash
curl http://127.0.0.1:8917/api/health
curl 'http://127.0.0.1:8917/api/dashboard'
curl -G http://127.0.0.1:8917/api/stations --data-urlencode 'county=桃園市' -d 'level=warning'
curl 'http://127.0.0.1:8917/api/warning-stations?limit=10'
curl 'http://127.0.0.1:8917/api/timeseries?limit=10'
curl 'http://127.0.0.1:8917/api/indicators'
curl -X POST http://127.0.0.1:8917/api/classify -H 'content-type: application/json' -d '{"value_m":35.4}'
# 上例回 unknown（高程基準、無匯入警戒值），不得解讀為安全或危險。
```

## 輸入輸出 / Input & output notes

- 測站物件含 `level`（normal/watch/warning/danger/unknown）、`level_basis`（imported/demo/none）、`level_reason`、`ratio_to_warning`、`trend`（rising/falling/stable/unknown）、`timestamp/fresh_1h`。
- 示範門檻預設注意 1.5／警戒 2.5／危險 3.5 m，僅套用測值 ≤5 m 的相對水深型測站；匯入警戒值優先。
- 匯入上限 512 KB／2,000 列；電話、聯絡人、email 等個資欄位自動捨棄，不落地。
- 回報結果時附資料時間、判讀依據（示範/匯入/無法判讀）與非官方聲明。

## 限制 / Limitations

- 非官方警戒發布；示範門檻需主管機關核定，`unknown` 不代表安全，緊急狀況撥打 119。
- IoW 上游無警戒水位欄位、測值基準混雜（相對水深/絕對高程）。
- 都市淹水感知器需 IoW 會員，未串接；匯入/示範淹水資料非即時感測值。
- 趨勢與歷線為本機快照累積，非官方歷史資料庫；`demo_series` 為合成示範，`/api/timeseries` 不足 2 點回 `cannot_judge` 且不給合成序列。指標的官方警戒判讀未全覆蓋匯入門檻時為 `cannot_judge`，demo 分級不得講成安全/官方警戒。
- 訂閱規則僅示範，未接 Telegram/簡訊，`pushed` 永遠為 false。
- 上游快取 10 分鐘，失敗回舊快取標 `stale`；勿把舊值講成即時。

## 安全 / Safety

僅綁 127.0.0.1、無金鑰。寫入端點（thresholds/flood-sensors/subscriptions 的 POST/DELETE）會改變本機狀態，agent 調用前需使用者確認，不要自動重試。匯入內容勿含個資（雖會自動捨棄已知個資欄位）。

- 不要把任何金鑰/token 寫入本檔、README、程式碼或 commit；範例一律佔位符。Never commit keys/tokens; use placeholders in docs and examples.
- 本工具為輔助參考，AI 產出須經使用者專業判斷，不得作為行政處分/正式警戒之唯一依據。AI output requires professional human judgment and must not be the sole basis for official decisions.

## 雙語摘要 / Bilingual summary

- 繁體中文：台灣水位警戒/淹水感測整合平台，本機 Rust axum 服務（`http://127.0.0.1:8917`）；先健康檢查、再呼叫、結果附判讀依據與非官方聲明；無法判讀不代表安全，寫入端點需使用者確認。
- English: Taiwan Water-Level Alert & Flood-Sensor Platform, a local Rust axum service at `http://127.0.0.1:8917`. Health-check first, report the classification basis and the not-official disclaimer with results; Unknown does not mean safe, and write endpoints require user confirmation.
