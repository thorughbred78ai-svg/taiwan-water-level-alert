# API 文件 / API Reference — taiwan-water-level-alert

台灣水位警戒/淹水感測整合平台 · Creator: HHHuang · MIT · Base URL: `http://127.0.0.1:8917`

依實際路由盤點（`src/main.rs`），未列出的端點不存在。寫入端點僅供本機使用，AI agent 調用前需使用者確認。非官方警戒發布；示範門檻需主管機關核定，無法判讀不代表安全。

Inventoried from the actual routes in `src/main.rs`; unlisted endpoints do not exist. Write endpoints are for local use; an AI agent must get user confirmation before calling them. Not an official warning service; demo thresholds require authority approval and Unknown does not mean safe.

## 共通參數 / Common parameters

示範門檻參數（多數 GET 端點可用，須滿足 `watch<warning<danger`，否則回退預設 1.5/2.5/3.5）：
Demo threshold parameters (accepted by most GET endpoints; must satisfy `watch<warning<danger`, otherwise defaults 1.5/2.5/3.5 are used):

```text
watch=1.5&warning=2.5&danger=3.5
```

測站物件 / Station object：

```json
{
  "station_id": "3765500RV010", "name": "站名", "county": "臺灣省花蓮縣",
  "county_short": "花蓮縣", "town": "吉安鄉", "basin": "流域名",
  "lat": 23.97, "lon": 121.58, "admin": "管理機關",
  "value_m": 4.949, "measurement_name": "水位 / ...",
  "timestamp": "2026-12-25T17:04:46+08:00", "age_secs": 300, "fresh_1h": true,
  "level": "danger", "level_basis": "demo",
  "level_reason": "demo_threshold_relative_depth",
  "thresholds": null, "ratio_to_warning": 1.98,
  "trend": "stable", "trend_delta_m": 0.0, "trend_points": 2
}
```

- `level`: `normal|watch|warning|danger|unknown`（邊界值歸入較高等級）
- `level_basis`: `imported`（匯入警戒值）｜`demo`（示範門檻，僅測值 ≤5 m）｜`none`（無法判讀）
- `level_reason`: `imported_threshold|demo_threshold_relative_depth|elevation_datum_no_official_threshold|no_valid_value|anomalous_value|stale_over_3h|no_timestamp|invalid_imported_threshold`（`anomalous_value`：≤-10 m 的 sentinel/可疑負值，標 unknown 不標正常）
- 測站物件另含 `anomaly_count`（該站被排除的 sentinel/極端主測值數）
- `trend`: `rising|falling|stable|unknown`（變化門檻 0.05 m）

## 端點 / Endpoints

| 方法 Method | 路徑 Path | 說明 Description | 輸入 Input | 輸出 Output |
|---|---|---|---|---|
| GET | `/` | 儀表板 Dashboard | - | HTML（雙語） |
| GET | `/api/health` | 健康檢查 | - | `{status,service,version}` |
| GET | `/api/sources` | 來源狀態（含淹水感測需會員標示與即時 401 probe） | - | `{sources:[{id,name_zh,name_en,upstream_url,auth,status,count,latest_timestamp,http_status_probe,note_zh,note_en}],disclaimer_zh,disclaimer_en}` |
| GET | `/api/dashboard` | 儀表板彙總 | 門檻參數 | `{total,fresh_1h,latest_timestamp,counts{normal,watch,warning,danger,unknown},level_reasons,imported_threshold_stations,counties[],top_closest_to_warning[],stale,cache_age_secs,disclaimer_*}` |
| GET | `/api/stations` | 測站清單（等級/接近警戒排序） | `county,q,level,limit(1..5000,預設500)`,門檻參數 | `{total,returned,demo_thresholds,stale,cache_age_secs,stations[]}` |
| GET | `/api/stations.geojson` | 測站 GeoJSON（無座標不放） | 同上（limit 預設 5000） | FeatureCollection + `no_coordinates,stale` |
| GET | `/api/warning-stations` | 警戒清單（注意以上） | `county,q,limit`,門檻參數 | `{total,returned,stations[],demo_thresholds,stale}` |
| GET | `/api/ncdr` | NCDR 即時防災警戒 | `q,limit(1..1000,預設100)` | `{total,returned,stale,cache_age_secs,alerts[{id,title,agency,updated,status,msg_type,effective,expires,link}]}` |
| GET | `/api/trend` | 單站趨勢（本機快照累積） | `station_id`（必填） | `{station_id,station_name,found,points[{epoch,value_m}],point_count,trend,trend_delta_m,demo,demo_series,note_zh,note_en}`；快照 <2 點時 `demo=true` 且 `demo_series` 為合成示範 |
| GET | `/api/timeseries` | 歷線目錄或單站歷線（本機累積 IoW 快照；異常 sentinel/極端值排除計數、不內插；無免金鑰官方歷史源） | 無 `station_id`：`county,q,limit(1..500,預設50)`；有：`station_id` | 目錄 `{datasets[{id,name_zh,name_en,unit,status,coverage}],series_index_total,series_index[{station_id,name,point_count,status,last_time,latest_m}]}`；單站 `{station_id,found,status:ok\|cannot_judge,points[{epoch,time,value_m}],point_count,excluded_anomaly_count,stats{count,min_m,max_m,mean_m,latest_m,first_time,last_time,span_secs},trend,official_history{status:cannot_judge},source_zh,source_en}`；有效點 <2 回 `cannot_judge`，不給合成序列 |
| GET | `/api/timeseries.csv` | 單站歷線 CSV（別名 `/api/export/timeseries.csv`） | `station_id`（必填） | CSV `station_id,epoch,time_taipei,value_m,source`（僅有效點） |
| GET | `/api/indicators` | 指標儀表板 | `county,q`,門檻參數 | `{total_stations,levels,level_basis,level_reasons,official_alert_judgement,imported_threshold_coverage_pct,completeness{with_value_pct,valid_value_pct,no_timestamp},freshness{fresh_1h_pct,fresh_3h_pct,stale_over_3h,latest_timestamp},anomalies{excluded_sentinel_or_extreme_measurements,suspect_current_values,excluded_snapshot_points},highest_ratio_to_warning,highest_value_station,highest_value_judgement:cannot_judge,trends,top_rising,snapshot_coverage}`；官方判讀未全覆蓋匯入門檻時 `cannot_judge`，demo 不標安全 |
| GET | `/api/export/stations.csv` | 測站 CSV 匯出 | `county,q,level`,門檻參數 | `text/csv` 附件 |
| GET | `/api/export/warnings.csv` | 警戒清單 CSV 匯出 | `county,q`,門檻參數 | `text/csv` 附件 |
| GET | `/api/export/trend.csv` | 趨勢 CSV 匯出 | `station_id`（必填） | `text/csv` 附件 |
| GET | `/api/thresholds` | 已匯入警戒值清單 | - | `{total,thresholds[{station_id,watch,warning,danger,source}]}` |
| POST | `/api/thresholds` | **寫入** 匯入警戒值 CSV | `{"content":"station_id,watch,warning,danger,source\n...","mode":"replace\|append"}`（≤512 KB、≤2,000 列、個資欄位捨棄） | `{imported,total,dropped_pii_columns}` |
| DELETE | `/api/thresholds` | **寫入** 清除匯入警戒值 | - | `{total:0}` |
| GET | `/api/flood-sensors` | 淹水感測清單（匯入/示範）+ 上游需會員標示 | - | `{upstream{status:"requires-member",note_zh,note_en},total,demo_thresholds_m,sensors[{id,name,county,town,lat,lon,depth_m,timestamp,demo,source,level,level_basis}]}` |
| POST | `/api/flood-sensors` | **寫入** 匯入淹水感測或載入示範 | `{"demo":true}` 或 `{"format":"csv\|geojson","content":"...","mode":"replace\|append"}`（≤512 KB、個資欄位捨棄；CSV 欄位 `id,name,county,town,lat,lon,depth_m|depth_cm,timestamp`） | `{imported,total,dropped_pii_columns}` |
| DELETE | `/api/flood-sensors` | **寫入** 清除淹水感測 | - | `{total:0}` |
| GET | `/api/subscriptions` | 訂閱規則示範清單 | - | `{total,demo:true,note_zh,note_en,subscriptions[]}` |
| POST | `/api/subscriptions` | **寫入** 新增訂閱規則（示範，不推播） | `{"county":"","station_id":"","min_level":"watch\|warning\|danger","channel":"local-test\|telegram-demo-not-connected\|sms-demo-not-connected","note":""}`（上限 100） | 201 `{subscription,demo:true,pushed:false}` |
| DELETE | `/api/subscriptions/{id}` | **寫入** 刪除訂閱規則 | path id | `{removed}` |
| POST | `/api/subscriptions/test` | 本機測試比對（不推播） | 門檻參數（query） | `{demo:true,pushed:false,results[{subscription_id,channel,matched_count,matched_sample[],pushed:false}]}` |
| POST | `/api/classify` | 單值分級示範 | `{"value_m":2.6,"watch":1.5,"warning":2.5,"danger":3.5}` | `{value_m,demo_thresholds,level,level_basis,level_reason,disclaimer_*}`；門檻不合法回 400 |

## 錯誤 / Errors

- 400：參數不合法（`station_id` 格式、門檻順序、匯入內容無有效列、訂閱欄位不合法）
- 413：匯入內容超過 512 KB
- 502：上游抓取失敗且無舊快取
- 錯誤格式：`{"error":"..."}`

## curl 範例 / Examples

```bash
curl http://127.0.0.1:8917/api/health
curl 'http://127.0.0.1:8917/api/dashboard'
curl -G http://127.0.0.1:8917/api/stations --data-urlencode 'county=桃園市' -d 'level=warning' -d 'limit=20'
curl 'http://127.0.0.1:8917/api/warning-stations?limit=10'
curl 'http://127.0.0.1:8917/api/ncdr?limit=10'
curl 'http://127.0.0.1:8917/api/timeseries?limit=10'
curl 'http://127.0.0.1:8917/api/indicators'
curl -X POST http://127.0.0.1:8917/api/classify -H 'content-type: application/json' -d '{"value_m":2.6}'
# 寫入端點（需使用者確認後才調用）：
curl -X POST http://127.0.0.1:8917/api/flood-sensors -H 'content-type: application/json' -d '{"demo":true}'
```

## 限制 / Limitations

- 上游快取 10 分鐘，失敗回舊快取標 `stale`；判讀前先看 `timestamp/fresh_1h/stale`。
- IoW 無警戒水位欄位、測值基準混雜；`unknown` 不代表安全。
- 都市淹水感知器需會員未串接；匯入/示範資料非即時感測值。
- 訂閱規則僅示範，未接 Telegram/簡訊，不推播。
