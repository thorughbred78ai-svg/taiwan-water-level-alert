# MCP 調用說明 / MCP Invocation — taiwan-water-level-alert

台灣水位警戒/淹水感測整合平台 / Taiwan Water-Level Alert & Flood-Sensor Platform · Creator: HHHuang · MIT

## 現況（誠實標示）/ Current state

**本 repo 未內建 MCP server**，也未發布 MCP 套件。服務本體是本機 HTTP（Rust axum，`http://127.0.0.1:8917`）；AI Agent 目前應直接以 HTTP/curl 呼叫（見 [../SKILL.md](../SKILL.md) 與 [../docs/API.md](../docs/API.md)）。若你的 MCP host 需要 tool 介面，可用任一通用 HTTP-to-MCP wrapper 把下表端點逐一映射為 tool；映射是呼叫端設定，不是本 repo 提供的程式，下方 wrapper 範例**未隨專案發布、未經本專案測試**。

**This repo does not ship an MCP server** and publishes no MCP package. Call the local HTTP API directly, or map the endpoints below to tools with a generic HTTP-to-MCP wrapper on the caller side. The wrapper example below is **not shipped or tested with this project**.

## 建議 tool 映射 / Suggested tool mapping

| Tool 名稱（建議） | 對應 HTTP | 用途 | 寫入？ |
|---|---|---|---|
| `taiwan_water_level_alert_get_api_health` | GET `/api/health` | 健康檢查 | 否 |
| `taiwan_water_level_alert_get_api_sources` | GET `/api/sources` | 來源狀態（含淹水感測需會員） | 否 |
| `taiwan_water_level_alert_get_api_dashboard` | GET `/api/dashboard` | 各等級站數/縣市彙總 | 否 |
| `taiwan_water_level_alert_get_api_stations` | GET `/api/stations` | 測站清單與分級 | 否 |
| `taiwan_water_level_alert_get_api_stations_geojson` | GET `/api/stations.geojson` | 測站 GeoJSON | 否 |
| `taiwan_water_level_alert_get_api_warning_stations` | GET `/api/warning-stations` | 警戒清單 | 否 |
| `taiwan_water_level_alert_get_api_ncdr` | GET `/api/ncdr` | NCDR 警戒 | 否 |
| `taiwan_water_level_alert_get_api_trend` | GET `/api/trend` | 單站趨勢 | 否 |
| `taiwan_water_level_alert_get_api_timeseries` | GET `/api/timeseries` | 歷線目錄/單站歷線（不足 2 點 cannot_judge） | 否 |
| `taiwan_water_level_alert_get_api_indicators` | GET `/api/indicators` | 指標儀表板（官方判讀 cannot_judge 時不得講成安全） | 否 |
| `taiwan_water_level_alert_post_api_classify` | POST `/api/classify` | 單值分級示範（無持久化） | 否 |
| `taiwan_water_level_alert_post_api_thresholds` | POST `/api/thresholds` | 匯入警戒值 | **是，需使用者確認** |
| `taiwan_water_level_alert_post_api_flood_sensors` | POST `/api/flood-sensors` | 淹水感測匯入/示範 | **是，需使用者確認** |
| `taiwan_water_level_alert_post_api_subscriptions` | POST `/api/subscriptions` | 新增訂閱規則示範 | **是，需使用者確認** |
| `taiwan_water_level_alert_post_api_subscriptions_test` | POST `/api/subscriptions/test` | 本機測試比對（不推播） | 否 |

## Wrapper 設定要點 / Wrapper configuration notes

- Base URL 固定 `http://127.0.0.1:8917`；先以 `GET /api/health` 健康檢查，服務未啟動時回報錯誤，不要回傳假造資料。
- Tool 的 input schema 直接採 [../docs/API.md](../docs/API.md) 表格的「輸入」欄；輸出原樣回傳 JSON/CSV/GeoJSON，錯誤時回傳 HTTP 狀態碼與錯誤訊息。
- 寫入型端點（thresholds/flood-sensors/subscriptions 的 POST/DELETE）有持久化效果，wrapper 應標示為需確認操作，agent 調用前需使用者確認，不要自動重試。
- 本服務無金鑰；不要為了遠端 MCP 把服務改綁公網位址，wrapper 與服務應在同一台機器。
- 回報分級結果時必須附判讀依據（imported/demo/none）與非官方聲明；`unknown` 不得解讀為安全。

## HTTP-to-MCP wrapper 範例（未隨專案發布/測試）/ Wrapper example (not shipped or tested)

以下為呼叫端自行撰寫的示意（Python 標準函式庫），把兩個唯讀端點包成函式；實際 MCP server 框架（stdio/HTTP transport、tool schema 註冊）由呼叫端依其 host 文件實作：

```python
import json, urllib.parse, urllib.request

BASE = "http://127.0.0.1:8917"

def call(path, params=None):
    url = BASE + path
    if params:
        url += "?" + urllib.parse.urlencode(params)
    with urllib.request.urlopen(url, timeout=30) as r:
        return json.load(r)

# Tool: taiwan_water_level_alert_get_api_dashboard
def get_dashboard(watch=1.5, warning=2.5, danger=3.5):
    return call("/api/dashboard", {"watch": watch, "warning": warning, "danger": danger})

# Tool: taiwan_water_level_alert_get_api_stations
def get_stations(county="", level="", limit=100):
    params = {"limit": limit}
    if county:
        params["county"] = county
    if level:
        params["level"] = level
    return call("/api/stations", params)
```

## 直接呼叫範例 / Direct call examples

```bash
curl http://127.0.0.1:8917/api/health
curl 'http://127.0.0.1:8917/api/dashboard'
curl -G http://127.0.0.1:8917/api/stations --data-urlencode 'county=<縣市名稱>' -d 'level=warning'
```

## 限制 / Limitations

- 非官方警戒發布；示範門檻需主管機關核定，無法判讀不代表安全。
- 都市淹水感知器需 IoW 會員未串接；訂閱規則僅示範、不推播。
- 上游快取 10 分鐘，失敗回舊快取標 `stale`；判讀前先看資料時間。
