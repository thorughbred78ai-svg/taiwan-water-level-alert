// 台灣水位警戒/淹水感測整合平台 / Taiwan Water-Level Alert & Flood-Sensor Platform
// Creator: HHHuang. License: MIT.
//
// 資料來源（2026-12-25 實測）：
//   - 經濟部水利署水資源物聯網 IoW 河川/區排水位 iot.wra.gov.tw/river/stations
//     免金鑰 200，全台 1,712 站；上游不含警戒水位欄位，測值混有相對水深（<=5m）
//     與絕對高程（>5m）兩種基準。
//   - NCDR 即時防災警戒 Atom/CAP feed，免金鑰 200。
//   - 都市淹水感知器 iot.wra.gov.tw/uswg/stations 實測 HTTP 401，需 IoW 會員，
//     本平台誠實標示「需會員，未串接」，不繞過登入、不假造感測值；
//     改提供 CSV/GeoJSON 匯入與示範資料。
//
// 警戒判讀原則（避免假安全）：
//   - 使用者匯入的官方/主管機關警戒值優先（basis=imported，來源由匯入者註明）。
//   - 無匯入值且測值 <=5m（相對水深型）才套用可調整「示範門檻」（basis=demo），
//     明標示範、需主管機關核定，非官方警戒發布。
//   - 測值 >5m（絕對高程型）無匯入警戒值、無測值、測值過舊或無效值
//     一律標「無法判讀」(unknown)，不計入正常、不顯示為安全。
//
// v1.2.0 時間序列/指標：歷線來自本機累積之 IoW 即時快照（真實測值、標期間），
// 無免金鑰官方歷史源時標 cannot_judge，不內插、不以合成序列冒充歷史；
// 異常值（sentinel <=-999、<= -10 m、>=10000 m 等）排除並計數。
//
// 上游抓取以系統 curl 子程序進行（與同系列專案一致）；快取 10 分鐘，
// 抓取失敗回舊快取並標 stale。本機狀態（門檻/淹水感測/訂閱規則/快照）
// 以 JSON 持久化於 STATE_DIR（預設 ./data），固定檔名、原子寫入、大小上限、
// 匯入消毒（個資欄位捨棄）。

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse, Json, Response},
    routing::{delete, get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const INDEX: &str = include_str!("index.html");
const CACHE_TTL_SECS: u64 = 600;
const IOW_RIVER: &str = "https://iot.wra.gov.tw/river/stations";
const IOW_FLOOD: &str = "https://iot.wra.gov.tw/uswg/stations";
const NCDR_FEED: &str = "https://alerts.ncdr.nat.gov.tw/RssAtomFeed.ashx";
const MAX_IMPORT_BYTES: usize = 512 * 1024;
const MAX_ROWS: usize = 2000;
const MAX_SUBSCRIPTIONS: usize = 100;
const MAX_SNAPSHOTS: usize = 72;
const STALE_UNKNOWN_SECS: i64 = 3 * 3600;

// ---------- types ----------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Thresholds {
    watch: f64,
    warning: f64,
    danger: f64,
}
impl Default for Thresholds {
    fn default() -> Self {
        Self { watch: 1.5, warning: 2.5, danger: 3.5 }
    }
}
impl Thresholds {
    fn valid(&self) -> bool {
        self.watch.is_finite()
            && self.warning.is_finite()
            && self.danger.is_finite()
            && self.watch < self.warning
            && self.warning < self.danger
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ImportedThreshold {
    station_id: String,
    watch: f64,
    warning: f64,
    danger: f64,
    source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FloodSensor {
    id: String,
    name: String,
    county: String,
    town: String,
    lat: Option<f64>,
    lon: Option<f64>,
    depth_m: Option<f64>,
    timestamp: String,
    demo: bool,
    source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Subscription {
    id: String,
    county: String,
    station_id: String,
    min_level: String,
    channel: String,
    note: String,
    created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Snapshot {
    ts: i64,
    values: HashMap<String, f64>,
}

#[derive(Clone)]
struct App {
    cache: Arc<Mutex<HashMap<String, (Instant, String)>>>,
    thresholds: Arc<Mutex<Vec<ImportedThreshold>>>,
    flood: Arc<Mutex<Vec<FloodSensor>>>,
    subscriptions: Arc<Mutex<Vec<Subscription>>>,
    snapshots: Arc<Mutex<Vec<Snapshot>>>,
    state_dir: PathBuf,
}

// ---------- persistence (fixed filenames, atomic write) ----------

fn state_path(dir: &std::path::Path, name: &str) -> PathBuf {
    // Fixed allowlisted filenames only: no user input reaches the path.
    assert!(matches!(
        name,
        "thresholds.json" | "flood_sensors.json" | "subscriptions.json" | "snapshots.json"
    ));
    dir.join(name)
}

fn load_json<T: for<'de> Deserialize<'de> + Default>(dir: &std::path::Path, name: &str) -> T {
    let p = state_path(dir, name);
    match std::fs::read_to_string(&p) {
        Ok(s) if s.len() <= 8 * 1024 * 1024 => serde_json::from_str(&s).unwrap_or_default(),
        _ => T::default(),
    }
}

fn save_json<T: Serialize>(dir: &std::path::Path, name: &str, v: &T) {
    let _ = std::fs::create_dir_all(dir);
    let p = state_path(dir, name);
    let tmp = p.with_extension("json.tmp");
    if let Ok(s) = serde_json::to_string(v) {
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

// ---------- helpers ----------

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_iso8601_epoch(s: &str) -> Option<i64> {
    let d: Vec<i64> = s.get(0..10)?.split('-').filter_map(|x| x.parse().ok()).collect();
    let t: Vec<i64> = s.get(11..19)?.split(':').filter_map(|x| x.parse().ok()).collect();
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    Some(days_from_civil(d[0], d[1], d[2]) * 86400 + t[0] * 3600 + t[1] * 60 + t[2] - 8 * 3600)
}

fn err_json(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

fn clean_text(s: &str, max_chars: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Personal-data column names that must be dropped on import.
fn is_pii_column(col: &str) -> bool {
    let c = col.to_ascii_lowercase();
    const KEYS: &[&str] = &[
        "phone", "tel", "mobile", "email", "contact", "owner", "id_card", "idcard",
        "passport", "address_person", "custodian",
    ];
    if KEYS.iter().any(|k| c.contains(k)) {
        return true;
    }
    ["電話", "手機", "聯絡", "姓名", "身分證", "保管人", "信箱", "電子郵件"]
        .iter()
        .any(|k| col.contains(k))
}

// ---------- classification ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Normal,
    Watch,
    Warning,
    Danger,
    Unknown,
}
impl Level {
    fn as_str(&self) -> &'static str {
        match self {
            Level::Normal => "normal",
            Level::Watch => "watch",
            Level::Warning => "warning",
            Level::Danger => "danger",
            Level::Unknown => "unknown",
        }
    }
    fn rank(&self) -> i32 {
        match self {
            Level::Unknown => -1,
            Level::Normal => 0,
            Level::Watch => 1,
            Level::Warning => 2,
            Level::Danger => 3,
        }
    }
    fn parse(s: &str) -> Option<Level> {
        match s {
            "normal" => Some(Level::Normal),
            "watch" => Some(Level::Watch),
            "warning" => Some(Level::Warning),
            "danger" => Some(Level::Danger),
            "unknown" => Some(Level::Unknown),
            _ => None,
        }
    }
}

fn classify_with(value: f64, t: &Thresholds) -> Level {
    if value >= t.danger {
        Level::Danger
    } else if value >= t.warning {
        Level::Warning
    } else if value >= t.watch {
        Level::Watch
    } else {
        Level::Normal
    }
}

/// Returns (level, basis, reason). basis: imported | demo | none.
fn classify(
    value: Option<f64>,
    age_secs: Option<i64>,
    imported: Option<&ImportedThreshold>,
    demo: &Thresholds,
) -> (Level, &'static str, &'static str) {
    let v = match value {
        Some(v) if v.is_finite() && v > -100.0 && v < 10000.0 => v,
        _ => return (Level::Unknown, "none", "no_valid_value"),
    };
    if v <= -10.0 {
        // Sentinel/suspect negative (e.g. -9999, -51 m): anomalous, never Normal.
        return (Level::Unknown, "none", "anomalous_value");
    }
    if let Some(age) = age_secs {
        if age > STALE_UNKNOWN_SECS {
            return (Level::Unknown, "none", "stale_over_3h");
        }
    } else {
        return (Level::Unknown, "none", "no_timestamp");
    }
    if let Some(it) = imported {
        let t = Thresholds { watch: it.watch, warning: it.warning, danger: it.danger };
        if t.valid() {
            return (classify_with(v, &t), "imported", "imported_threshold");
        }
        return (Level::Unknown, "none", "invalid_imported_threshold");
    }
    if v > 5.0 {
        // Absolute-elevation datum: a universal demo threshold would be
        // meaningless and could imply false safety/danger. Unknown, not safe.
        return (Level::Unknown, "none", "elevation_datum_no_official_threshold");
    }
    (classify_with(v, demo), "demo", "demo_threshold_relative_depth")
}

/// Trend from (epoch, value) points sorted ascending. Returns (trend, delta_m).
fn trend_of(points: &[(i64, f64)]) -> (&'static str, Option<f64>) {
    if points.len() < 2 {
        return ("unknown", None);
    }
    let (last_ts, last_v) = *points.last().unwrap();
    // Prefer a reference at least 20 minutes old; fall back to earliest >=5 min.
    let reference = points
        .iter()
        .rev()
        .find(|(ts, _)| last_ts - ts >= 20 * 60)
        .or_else(|| points.iter().find(|(ts, _)| last_ts - ts >= 5 * 60));
    match reference {
        Some((_, ref_v)) => {
            let delta = last_v - ref_v;
            if delta > 0.05 {
                ("rising", Some(delta))
            } else if delta < -0.05 {
                ("falling", Some(delta))
            } else {
                ("stable", Some(delta))
            }
        }
        None => ("unknown", None),
    }
}

fn flood_level(depth_m: Option<f64>) -> Level {
    match depth_m {
        Some(d) if d.is_finite() && d >= 0.0 && d < 100.0 => {
            if d >= 0.5 {
                Level::Danger
            } else if d >= 0.3 {
                Level::Warning
            } else if d >= 0.1 {
                Level::Watch
            } else {
                Level::Normal
            }
        }
        _ => Level::Unknown,
    }
}

// ---------- upstream fetch (curl subprocess, cached) ----------

async fn curl_text(url: &str) -> Result<String, String> {
    let out = tokio::process::Command::new("curl")
        .args([
            "-sL",
            "-m",
            "30",
            "-A",
            "taiwan-water-level-alert/1.0 (+https://github.com/thorughbred78ai-svg/taiwan-water-level-alert)",
            url,
        ])
        .output()
        .await
        .map_err(|e| format!("curl spawn failed: {e}"))?;
    if out.stdout.is_empty() {
        return Err(format!("upstream empty response (curl exit {:?})", out.status.code()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn curl_status(url: &str) -> u16 {
    let out = tokio::process::Command::new("curl")
        .args(["-s", "-o", "/dev/null", "-w", "%{http_code}", "-m", "15", url])
        .output()
        .await;
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().parse().unwrap_or(0),
        Err(_) => 0,
    }
}

/// Returns (body, stale, cache_age_secs, was_cache_miss).
async fn fetch_cached(app: &App, url: &str) -> Result<(String, bool, u64, bool), String> {
    {
        let cache = app.cache.lock().unwrap();
        if let Some((at, body)) = cache.get(url) {
            let age = at.elapsed().as_secs();
            if age < CACHE_TTL_SECS {
                return Ok((body.clone(), false, age, false));
            }
        }
    }
    match curl_text(url).await {
        Ok(body) => {
            app.cache
                .lock()
                .unwrap()
                .insert(url.to_string(), (Instant::now(), body.clone()));
            Ok((body, false, 0, true))
        }
        Err(e) => {
            let cache = app.cache.lock().unwrap();
            if let Some((at, body)) = cache.get(url) {
                Ok((body.clone(), true, at.elapsed().as_secs(), false))
            } else {
                Err(e)
            }
        }
    }
}

// ---------- stations ----------

#[derive(Clone, Debug)]
struct Station {
    station_id: String,
    name: String,
    county: String,
    county_short: String,
    town: String,
    basin: String,
    lat: Option<f64>,
    lon: Option<f64>,
    admin: String,
    value_m: Option<f64>,
    measurement_name: String,
    timestamp: String,
    anomaly_count: usize,
}

fn county_short(c: &str) -> String {
    c.trim_start_matches("臺灣省").trim_start_matches("福建省").to_string()
}

fn parse_stations(body: &str) -> Result<Vec<Station>, String> {
    let arr: Vec<Value> = match serde_json::from_str::<Value>(body) {
        Ok(Value::Array(v)) => v,
        Ok(Value::Object(ref o)) if o.contains_key("message") => Vec::new(),
        _ => return Err("upstream response is not a station list".into()),
    };
    let mut out = Vec::with_capacity(arr.len());
    for st in &arr {
        // Primary water-level measurement: exact 水位 first, then checked,
        // excluding forecasts/old series; cm converted to m; sentinel dropped.
        let mut cands: Vec<(i32, String, f64, String)> = Vec::new();
        let mut anomaly_count = 0usize;
        for m in st["Measurements"].as_array().cloned().unwrap_or_default() {
            let name = m["Name"].as_str().unwrap_or("");
            let ts = m["TimeStamp"].as_str().unwrap_or("");
            if ts.starts_with("0001") || name.contains("預測") || name.contains("old") {
                continue;
            }
            if !name.contains("水位") {
                continue;
            }
            let is_primary = name == "水位" || name.contains("檢核");
            let raw = match m["Value"].as_f64() {
                Some(v) if v.is_finite() => v,
                _ => continue,
            };
            let unit = m["SIUnit"].as_str().unwrap_or("m");
            let value_m = if unit == "cm" { raw / 100.0 } else { raw };
            if raw <= -999.0 || !(-100.0..10000.0).contains(&value_m) {
                // Sentinel (-9999 / -999998) or extreme value: excluded, counted.
                if is_primary {
                    anomaly_count += 1;
                }
                continue;
            }
            let prio = if name == "水位" {
                0
            } else if name.contains("檢核") {
                1
            } else {
                2
            };
            let full = m["FullName"].as_str().unwrap_or(name).to_string();
            cands.push((prio, ts.to_string(), value_m, format!("{name} / {full}")));
        }
        cands.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(b.1.cmp(&a.1))
                .then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
        });
        let (value_m, timestamp, measurement_name) = match cands.first() {
            Some((_, ts, v, n)) => (Some(*v), ts.clone(), n.clone()),
            None => (None, String::new(), String::new()),
        };
        let county = st["CountyName"].as_str().unwrap_or("").to_string();
        out.push(Station {
            station_id: st["StationId"].as_str().unwrap_or("").to_string(),
            name: st["Name"].as_str().unwrap_or("").to_string(),
            county_short: county_short(&county),
            county,
            town: st["TownName"].as_str().unwrap_or("").to_string(),
            basin: st["BasinName"].as_str().unwrap_or("").to_string(),
            lat: st["Latitude"].as_f64().filter(|v| *v != 0.0),
            lon: st["Longtiude"].as_f64().filter(|v| *v != 0.0),
            admin: st["AdminName"].as_str().unwrap_or("").to_string(),
            value_m,
            measurement_name,
            timestamp,
            anomaly_count,
        });
    }
    Ok(out)
}

struct StationBundle {
    stations: Vec<Station>,
    stale: bool,
    cache_age_secs: u64,
}

async fn load_stations(app: &App) -> Result<StationBundle, String> {
    let (body, stale, age, miss) = fetch_cached(app, IOW_RIVER).await?;
    let stations = parse_stations(&body)?;
    if miss && !stale {
        record_snapshot(app, &stations);
    }
    Ok(StationBundle { stations, stale, cache_age_secs: age })
}

fn record_snapshot(app: &App, stations: &[Station]) {
    let now = now_epoch();
    let mut snaps = app.snapshots.lock().unwrap();
    if let Some(last) = snaps.last() {
        if now - last.ts < 300 {
            return;
        }
    }
    let values: HashMap<String, f64> = stations
        .iter()
        .filter_map(|s| {
            s.value_m
                .filter(|v| valid_series_value(*v))
                .map(|v| (s.station_id.clone(), v))
        })
        .collect();
    if values.is_empty() {
        return;
    }
    snaps.push(Snapshot { ts: now, values });
    while snaps.len() > MAX_SNAPSHOTS {
        snaps.remove(0);
    }
    let dir = app.state_dir.clone();
    let copy = snaps.clone();
    drop(snaps);
    save_json(&dir, "snapshots.json", &copy);
}

/// A value usable in a time series: excludes sentinels (-9999/-999998),
/// suspect negatives (<= -10 m) and extremes (>= 10000 m). No interpolation.
fn valid_series_value(v: f64) -> bool {
    v.is_finite() && v > -10.0 && v < 10000.0
}

fn epoch_to_iso_taipei(epoch: i64) -> String {
    let t = epoch + 8 * 3600;
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+08:00",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

/// Valid series points plus the count of excluded anomalous points.
fn series_points(
    app: &App,
    station_id: &str,
    current: Option<(i64, f64)>,
) -> (Vec<(i64, f64)>, usize) {
    let snaps = app.snapshots.lock().unwrap();
    let mut raw: Vec<(i64, f64)> = snaps
        .iter()
        .filter_map(|s| s.values.get(station_id).map(|v| (s.ts, *v)))
        .collect();
    drop(snaps);
    if let Some(p) = current {
        // Avoid duplicating the just-recorded snapshot: its timestamp is the
        // recording time, the current point carries the measurement time.
        let dup = raw
            .iter()
            .max_by_key(|(t, _)| *t)
            .map(|(t, v)| (p.0 - t).abs() <= 900 && *v == p.1)
            .unwrap_or(false);
        if !dup {
            raw.push(p);
        }
    }
    raw.sort_by_key(|(t, _)| *t);
    let mut excluded = 0usize;
    let mut by_ts: std::collections::BTreeMap<i64, f64> = std::collections::BTreeMap::new();
    for (ts, v) in raw {
        if valid_series_value(v) {
            by_ts.insert(ts, v);
        } else {
            excluded += 1;
        }
    }
    (by_ts.into_iter().collect(), excluded)
}

fn station_points(app: &App, station_id: &str, current: Option<(i64, f64)>) -> Vec<(i64, f64)> {
    series_points(app, station_id, current).0
}

fn series_stats(pts: &[(i64, f64)]) -> Value {
    if pts.is_empty() {
        return json!({"count":0,"min_m":null,"max_m":null,"mean_m":null,
            "latest_m":null,"first_epoch":null,"last_epoch":null,
            "first_time":null,"last_time":null,"span_secs":null,"delta_first_last_m":null});
    }
    let min = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let mean = pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64;
    json!({
        "count": pts.len(), "min_m": min, "max_m": max,
        "mean_m": (mean * 1000.0).round() / 1000.0,
        "latest_m": pts.last().unwrap().1,
        "first_epoch": pts.first().unwrap().0, "last_epoch": pts.last().unwrap().0,
        "first_time": epoch_to_iso_taipei(pts.first().unwrap().0),
        "last_time": epoch_to_iso_taipei(pts.last().unwrap().0),
        "span_secs": pts.last().unwrap().0 - pts.first().unwrap().0,
        "delta_first_last_m": ((pts.last().unwrap().1 - pts.first().unwrap().1) * 1000.0).round() / 1000.0,
    })
}

/// Snapshot-archive coverage across all stations (valid points only).
fn snapshot_coverage(app: &App) -> Value {
    let snaps = app.snapshots.lock().unwrap();
    let mut per_station: HashMap<&str, usize> = HashMap::new();
    let mut valid_points = 0usize;
    let mut excluded = 0usize;
    for snap in snaps.iter() {
        for (id, v) in &snap.values {
            if valid_series_value(*v) {
                *per_station.entry(id.as_str()).or_insert(0) += 1;
                valid_points += 1;
            } else {
                excluded += 1;
            }
        }
    }
    let first = snaps.first().map(|s| s.ts);
    let last = snaps.last().map(|s| s.ts);
    json!({
        "snapshot_count": snaps.len(),
        "max_snapshots": MAX_SNAPSHOTS,
        "first_epoch": first, "last_epoch": last,
        "first_time": first.map(epoch_to_iso_taipei),
        "last_time": last.map(epoch_to_iso_taipei),
        "stations_with_points": per_station.len(),
        "stations_with_2plus_points": per_station.values().filter(|c| **c >= 2).count(),
        "valid_points": valid_points,
        "excluded_anomaly_points": excluded,
    })
}

fn pct(part: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        ((part as f64 / total as f64) * 10000.0).round() / 100.0
    }
}

#[derive(Deserialize, Clone)]
struct StationQ {
    county: Option<String>,
    q: Option<String>,
    level: Option<String>,
    limit: Option<usize>,
    watch: Option<f64>,
    warning: Option<f64>,
    danger: Option<f64>,
}

fn demo_thresholds(q: &StationQ) -> Thresholds {
    let d = Thresholds::default();
    let t = Thresholds {
        watch: q.watch.unwrap_or(d.watch),
        warning: q.warning.unwrap_or(d.warning),
        danger: q.danger.unwrap_or(d.danger),
    };
    if t.valid() { t } else { d }
}

fn enrich(
    app: &App,
    s: &Station,
    demo: &Thresholds,
    imported_map: &HashMap<String, ImportedThreshold>,
) -> Value {
    let ts_epoch = parse_iso8601_epoch(&s.timestamp);
    let age = ts_epoch.map(|e| now_epoch() - e);
    let imported = imported_map.get(&s.station_id);
    let (level, basis, reason) = classify(s.value_m, age, imported, demo);
    let pts = station_points(app, &s.station_id, ts_epoch.zip(s.value_m));
    let (trend, delta) = trend_of(&pts);
    let warn_ref = imported.map(|i| i.warning).unwrap_or(demo.warning);
    let ratio = match (s.value_m, level) {
        (Some(v), l) if l != Level::Unknown && warn_ref > 0.0 => Some(v / warn_ref),
        _ => None,
    };
    json!({
        "station_id": s.station_id,
        "name": s.name,
        "county": s.county,
        "county_short": s.county_short,
        "town": s.town,
        "basin": s.basin,
        "lat": s.lat,
        "lon": s.lon,
        "admin": s.admin,
        "value_m": s.value_m,
        "measurement_name": s.measurement_name,
        "timestamp": if s.timestamp.is_empty() { Value::Null } else { json!(s.timestamp) },
        "age_secs": age,
        "fresh_1h": age.map(|a| a.abs() < 3600).unwrap_or(false),
        "level": level.as_str(),
        "level_basis": basis,
        "level_reason": reason,
        "thresholds": imported.map(|i| json!({"watch": i.watch, "warning": i.warning, "danger": i.danger, "source": i.source})),
        "ratio_to_warning": ratio,
        "trend": trend,
        "trend_delta_m": delta,
        "trend_points": pts.len(),
        "anomaly_count": s.anomaly_count,
    })
}

fn imported_map(app: &App) -> HashMap<String, ImportedThreshold> {
    app.thresholds
        .lock()
        .unwrap()
        .iter()
        .map(|t| (t.station_id.clone(), t.clone()))
        .collect()
}

fn filter_stations<'a>(stations: &'a [Station], q: &StationQ) -> Vec<&'a Station> {
    let county = q.county.as_deref().unwrap_or("").trim();
    let kw = q.q.as_deref().unwrap_or("").trim();
    stations
        .iter()
        .filter(|s| {
            (county.is_empty() || s.county == county || s.county_short == county)
                && (kw.is_empty()
                    || s.name.contains(kw)
                    || s.town.contains(kw)
                    || s.basin.contains(kw)
                    || s.station_id.contains(kw))
        })
        .collect()
}

const DISCLAIMER_ZH: &str =
    "非官方警戒發布：示範門檻需主管機關核定，無法判讀不代表安全；防災決策以主管機關公告為準，緊急狀況撥打 119。";
const DISCLAIMER_EN: &str =
    "Not an official warning: demo thresholds require authority approval; unknown does not mean safe. Follow official announcements; call 119 in an emergency.";

async fn stations_api(State(app): State<App>, Query(q): Query<StationQ>) -> Response {
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let want_level = q.level.as_deref().unwrap_or("").trim().to_string();
    let mut items: Vec<Value> = filter_stations(&bundle.stations, &q)
        .into_iter()
        .map(|s| enrich(&app, s, &demo, &imap))
        .filter(|v| want_level.is_empty() || v["level"].as_str() == Some(want_level.as_str()))
        .collect();
    // Highest level first, then closest to warning threshold.
    items.sort_by(|a, b| {
        let ra = Level::parse(a["level"].as_str().unwrap_or("")).map(|l| l.rank()).unwrap_or(-1);
        let rb = Level::parse(b["level"].as_str().unwrap_or("")).map(|l| l.rank()).unwrap_or(-1);
        rb.cmp(&ra).then(
            b["ratio_to_warning"]
                .as_f64()
                .unwrap_or(-1.0)
                .partial_cmp(&a["ratio_to_warning"].as_f64().unwrap_or(-1.0))
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    let total = items.len();
    let limit = q.limit.unwrap_or(500).clamp(1, 5000);
    items.truncate(limit);
    Json(json!({
        "source": "經濟部水利署水資源物聯網 IoW 河川/區排水位站 (iot.wra.gov.tw)",
        "upstream_url": IOW_RIVER,
        "total": total,
        "returned": items.len(),
        "demo_thresholds": {"watch": demo.watch, "warning": demo.warning, "danger": demo.danger},
        "stale": bundle.stale,
        "cache_age_secs": bundle.cache_age_secs,
        "disclaimer_zh": DISCLAIMER_ZH,
        "disclaimer_en": DISCLAIMER_EN,
        "stations": items,
    }))
    .into_response()
}

async fn stations_geojson(State(app): State<App>, Query(q): Query<StationQ>) -> Response {
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let want_level = q.level.as_deref().unwrap_or("").trim().to_string();
    let limit = q.limit.unwrap_or(5000).clamp(1, 5000);
    let mut features = Vec::new();
    let mut no_coords = 0usize;
    for s in filter_stations(&bundle.stations, &q) {
        let v = enrich(&app, s, &demo, &imap);
        if !want_level.is_empty() && v["level"].as_str() != Some(want_level.as_str()) {
            continue;
        }
        match (s.lon, s.lat) {
            (Some(lon), Some(lat)) => {
                if features.len() < limit {
                    features.push(json!({
                        "type": "Feature",
                        "geometry": {"type": "Point", "coordinates": [lon, lat]},
                        "properties": v,
                    }));
                }
            }
            _ => no_coords += 1,
        }
    }
    Json(json!({
        "type": "FeatureCollection",
        "source": "經濟部水利署水資源物聯網 IoW 河川/區排水位站 (iot.wra.gov.tw)",
        "no_coordinates": no_coords,
        "stale": bundle.stale,
        "features": features,
    }))
    .into_response()
}

async fn dashboard(State(app): State<App>, Query(q): Query<StationQ>) -> Response {
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let items: Vec<Value> = bundle.stations.iter().map(|s| enrich(&app, s, &demo, &imap)).collect();
    let mut counts = HashMap::new();
    let mut reasons = HashMap::new();
    let mut counties: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for v in &items {
        *counts.entry(v["level"].as_str().unwrap_or("unknown").to_string()).or_insert(0usize) += 1;
        *reasons.entry(v["level_reason"].as_str().unwrap_or("").to_string()).or_insert(0usize) += 1;
        let c = counties.entry(v["county_short"].as_str().unwrap_or("").to_string()).or_default();
        *c.entry("total".to_string()).or_insert(0) += 1;
        *c.entry(v["level"].as_str().unwrap_or("unknown").to_string()).or_insert(0) += 1;
    }
    let mut county_list: Vec<Value> = counties
        .into_iter()
        .map(|(county, c)| {
            json!({
                "county": county,
                "total": c.get("total").copied().unwrap_or(0),
                "normal": c.get("normal").copied().unwrap_or(0),
                "watch": c.get("watch").copied().unwrap_or(0),
                "warning": c.get("warning").copied().unwrap_or(0),
                "danger": c.get("danger").copied().unwrap_or(0),
                "unknown": c.get("unknown").copied().unwrap_or(0),
            })
        })
        .collect();
    county_list.sort_by(|a, b| {
        let ka = a["danger"].as_u64().unwrap_or(0) * 100 + a["warning"].as_u64().unwrap_or(0) * 10 + a["watch"].as_u64().unwrap_or(0);
        let kb = b["danger"].as_u64().unwrap_or(0) * 100 + b["warning"].as_u64().unwrap_or(0) * 10 + b["watch"].as_u64().unwrap_or(0);
        kb.cmp(&ka).then(b["total"].as_u64().cmp(&a["total"].as_u64()))
    });
    let mut classified: Vec<&Value> = items.iter().filter(|v| v["level"] != "unknown").collect();
    classified.sort_by(|a, b| {
        b["ratio_to_warning"].as_f64().unwrap_or(-1.0)
            .partial_cmp(&a["ratio_to_warning"].as_f64().unwrap_or(-1.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let top: Vec<Value> = classified.iter().take(10).map(|v| (*v).clone()).collect();
    let latest = items.iter().filter_map(|v| v["timestamp"].as_str()).max().unwrap_or("").to_string();
    let fresh = items.iter().filter(|v| v["fresh_1h"] == json!(true)).count();
    let imported_count = items.iter().filter(|v| v["level_basis"] == "imported").count();
    Json(json!({
        "source": "經濟部水利署水資源物聯網 IoW 河川/區排水位站 (iot.wra.gov.tw)",
        "upstream_url": IOW_RIVER,
        "total": items.len(),
        "fresh_1h": fresh,
        "latest_timestamp": if latest.is_empty() { Value::Null } else { json!(latest) },
        "counts": {
            "normal": counts.get("normal").copied().unwrap_or(0),
            "watch": counts.get("watch").copied().unwrap_or(0),
            "warning": counts.get("warning").copied().unwrap_or(0),
            "danger": counts.get("danger").copied().unwrap_or(0),
            "unknown": counts.get("unknown").copied().unwrap_or(0),
        },
        "level_reasons": reasons,
        "imported_threshold_stations": imported_count,
        "demo_thresholds": {"watch": demo.watch, "warning": demo.warning, "danger": demo.danger},
        "counties": county_list,
        "top_closest_to_warning": top,
        "stale": bundle.stale,
        "cache_age_secs": bundle.cache_age_secs,
        "disclaimer_zh": DISCLAIMER_ZH,
        "disclaimer_en": DISCLAIMER_EN,
    }))
    .into_response()
}

async fn warning_stations(State(app): State<App>, Query(mut q): Query<StationQ>) -> Response {
    q.limit = Some(q.limit.unwrap_or(500));
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let mut items: Vec<Value> = filter_stations(&bundle.stations, &q)
        .into_iter()
        .map(|s| enrich(&app, s, &demo, &imap))
        .filter(|v| matches!(v["level"].as_str(), Some("watch" | "warning" | "danger")))
        .collect();
    items.sort_by(|a, b| {
        b["ratio_to_warning"].as_f64().unwrap_or(-1.0)
            .partial_cmp(&a["ratio_to_warning"].as_f64().unwrap_or(-1.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let total = items.len();
    items.truncate(q.limit.unwrap_or(500).clamp(1, 5000));
    Json(json!({
        "total": total, "returned": items.len(), "stations": items,
        "demo_thresholds": {"watch": demo.watch, "warning": demo.warning, "danger": demo.danger},
        "stale": bundle.stale,
        "disclaimer_zh": DISCLAIMER_ZH, "disclaimer_en": DISCLAIMER_EN,
    }))
    .into_response()
}

// ---------- NCDR ----------

fn xml_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&close)? + start;
    Some(
        block[start..end]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&")
            .trim()
            .to_string(),
    )
}

fn parse_ncdr_feed(xml: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for chunk in xml.split("<entry>").skip(1) {
        let entry = chunk.split("</entry>").next().unwrap_or("");
        let id = xml_tag(entry, "id").unwrap_or_default();
        let link = entry
            .split("href=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or("")
            .to_string();
        out.push(json!({
            "id": id,
            "title": xml_tag(entry, "title").unwrap_or_default(),
            "agency": id.split(['-', '_']).next().unwrap_or("").to_string(),
            "updated": xml_tag(entry, "updated"),
            "status": xml_tag(entry, "cap:status"),
            "msg_type": xml_tag(entry, "cap:msgType"),
            "effective": xml_tag(entry, "cap:effective"),
            "expires": xml_tag(entry, "cap:expires"),
            "link": link,
        }));
    }
    out
}

#[derive(Deserialize)]
struct NcdrQ {
    q: Option<String>,
    limit: Option<usize>,
}

async fn ncdr(State(app): State<App>, Query(q): Query<NcdrQ>) -> Response {
    let (body, stale, age, _) = match fetch_cached(&app, NCDR_FEED).await {
        Ok(v) => v,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let mut items = parse_ncdr_feed(&body);
    let kw = q.q.as_deref().unwrap_or("").trim().to_string();
    if !kw.is_empty() {
        items.retain(|it| it["title"].as_str().unwrap_or("").contains(&kw));
    }
    let total = items.len();
    items.truncate(q.limit.unwrap_or(100).clamp(1, 1000));
    Json(json!({
        "source": "國家災害防救科技中心 NCDR 即時防災資訊 (alerts.ncdr.nat.gov.tw)",
        "upstream_url": NCDR_FEED,
        "total": total, "returned": items.len(),
        "stale": stale, "cache_age_secs": age,
        "alerts": items,
    }))
    .into_response()
}

// ---------- trend ----------

#[derive(Deserialize)]
struct TrendQ {
    station_id: Option<String>,
}

async fn trend(State(app): State<App>, Query(q): Query<TrendQ>) -> Response {
    let sid = q.station_id.as_deref().unwrap_or("").trim().to_string();
    if !valid_id(&sid) {
        return err_json(StatusCode::BAD_REQUEST, "station_id required (alphanumeric, -, _, .)");
    }
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let station = bundle.stations.iter().find(|s| s.station_id == sid);
    let current = station.and_then(|s| parse_iso8601_epoch(&s.timestamp).zip(s.value_m));
    let pts = station_points(&app, &sid, current);
    let (trend, delta) = trend_of(&pts);
    let points: Vec<Value> = pts.iter().map(|(ts, v)| json!({"epoch": ts, "value_m": v})).collect();
    // Demo series only when accumulated snapshots are insufficient, clearly flagged.
    let demo_series: Vec<Value> = if pts.len() < 2 {
        let base = station.and_then(|s| s.value_m).unwrap_or(0.5);
        let now = now_epoch();
        (0..12)
            .map(|i| {
                let v = base + ((i as f64) * 0.7).sin() * 0.08;
                json!({"epoch": now - (11 - i) * 600, "value_m": (v * 1000.0).round() / 1000.0})
            })
            .collect()
    } else {
        Vec::new()
    };
    Json(json!({
        "station_id": sid,
        "station_name": station.map(|s| s.name.clone()),
        "found": station.is_some(),
        "points": points,
        "point_count": pts.len(),
        "trend": trend,
        "trend_delta_m": delta,
        "source": "accumulated local snapshots of WRA IoW realtime values (10-minute cache refresh, max 72 snapshots)",
        "demo": pts.len() < 2,
        "demo_series": demo_series,
        "note_zh": if pts.len() < 2 { "本機快照累積不足 2 點，demo_series 為示範序列，非歷史實測。" } else { "points 為本機累積快照，非官方歷史資料庫。" },
        "note_en": if pts.len() < 2 { "Fewer than 2 accumulated snapshots; demo_series is synthetic, not measured history." } else { "points are locally accumulated snapshots, not an official history archive." },
    }))
    .into_response()
}


// ---------- time series + indicators (v1.2.0) ----------

#[derive(Deserialize)]
struct TimeseriesQ {
    station_id: Option<String>,
    county: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

const TS_SOURCE_ZH: &str = "本機累積快照：水利署 IoW 河川/區排水位即時測值於快取更新時記錄（最多 72 個快照）；非官方歷史資料庫，服務閒置期間不累積。無免金鑰官方歷史源，官方歷史判讀標 cannot_judge；異常值排除並計數，不內插、不假造。";
const TS_SOURCE_EN: &str = "Locally accumulated snapshots of WRA IoW realtime river/drainage levels, recorded on cache refresh (max 72 snapshots); not an official history archive and nothing accumulates while idle. No key-free official history source is connected, so official-history judgement is cannot_judge; anomalous values are excluded and counted, never interpolated or fabricated.";

async fn timeseries(State(app): State<App>, Query(q): Query<TimeseriesQ>) -> Response {
    let sid = q.station_id.as_deref().unwrap_or("").trim().to_string();
    let bundle = load_stations(&app).await.ok();
    let stale = bundle.as_ref().map(|b| b.stale).unwrap_or(false);
    if !sid.is_empty() {
        if !valid_id(&sid) {
            return err_json(StatusCode::BAD_REQUEST, "invalid station_id");
        }
        let station = bundle
            .as_ref()
            .and_then(|b| b.stations.iter().find(|s| s.station_id == sid));
        let current = station.and_then(|s| parse_iso8601_epoch(&s.timestamp).zip(s.value_m));
        let (pts, excluded) = series_points(&app, &sid, current);
        let (trend, delta) = trend_of(&pts);
        let ok = pts.len() >= 2;
        return Json(json!({
            "dataset": "river_water_level",
            "station_id": sid,
            "station_name": station.map(|s| s.name.clone()),
            "county": station.map(|s| s.county.clone()),
            "county_short": station.map(|s| s.county_short.clone()),
            "town": station.map(|s| s.town.clone()),
            "basin": station.map(|s| s.basin.clone()),
            "found": station.is_some(),
            "unit": "m",
            "status": if ok { "ok" } else { "cannot_judge" },
            "judgement": if ok { "local_snapshot_series" } else { "cannot_judge" },
            "reason": if ok { "2plus_valid_snapshot_points" } else { "fewer_than_2_valid_snapshot_points" },
            "points": pts.iter().map(|(ts, v)| json!({"epoch": ts, "time": epoch_to_iso_taipei(*ts), "value_m": v})).collect::<Vec<_>>(),
            "point_count": pts.len(),
            "excluded_anomaly_count": excluded,
            "stats": series_stats(&pts),
            "trend": trend,
            "trend_delta_m": delta,
            "source_zh": TS_SOURCE_ZH,
            "source_en": TS_SOURCE_EN,
            "official_history": {"status": "cannot_judge",
                "note_zh": "未串接免金鑰官方歷史資料；本歷線僅為本機累積快照期間。",
                "note_en": "No key-free official history is connected; this series covers only the locally accumulated snapshot period."},
            "stale": stale,
            "disclaimer_zh": DISCLAIMER_ZH,
            "disclaimer_en": DISCLAIMER_EN,
        }))
        .into_response();
    }
    // Catalog: datasets + index of stations that have accumulated points.
    let coverage = snapshot_coverage(&app);
    let mut per_station: HashMap<String, (usize, i64, f64)> = HashMap::new();
    {
        let snaps = app.snapshots.lock().unwrap();
        for snap in snaps.iter() {
            for (id, v) in &snap.values {
                if valid_series_value(*v) {
                    let e = per_station.entry(id.clone()).or_insert((0, snap.ts, *v));
                    e.0 += 1;
                    if snap.ts >= e.1 {
                        e.1 = snap.ts;
                        e.2 = *v;
                    }
                }
            }
        }
    }
    let meta: HashMap<String, &Station> = bundle
        .as_ref()
        .map(|b| b.stations.iter().map(|s| (s.station_id.clone(), s)).collect())
        .unwrap_or_default();
    let county = q.county.as_deref().unwrap_or("").trim().to_string();
    let kw = q.q.as_deref().unwrap_or("").trim().to_string();
    let mut index: Vec<Value> = per_station
        .iter()
        .filter(|(id, _)| {
            let st = meta.get(*id);
            (county.is_empty()
                || st.map(|s| s.county == county || s.county_short == county).unwrap_or(false))
                && (kw.is_empty()
                    || id.contains(&kw)
                    || st.map(|s| s.name.contains(&kw) || s.town.contains(&kw) || s.basin.contains(&kw))
                        .unwrap_or(false))
        })
        .map(|(id, (count, last_ts, last_v))| {
            let st = meta.get(id);
            json!({
                "station_id": id,
                "name": st.map(|s| s.name.clone()),
                "county_short": st.map(|s| s.county_short.clone()),
                "town": st.map(|s| s.town.clone()),
                "basin": st.map(|s| s.basin.clone()),
                "point_count": count,
                "status": if *count >= 2 { "ok" } else { "cannot_judge" },
                "last_epoch": last_ts,
                "last_time": epoch_to_iso_taipei(*last_ts),
                "latest_m": last_v,
            })
        })
        .collect();
    index.sort_by(|a, b| {
        b["point_count"].as_u64().cmp(&a["point_count"].as_u64())
            .then(a["station_id"].as_str().cmp(&b["station_id"].as_str()))
    });
    let total_index = index.len();
    index.truncate(q.limit.unwrap_or(50).clamp(1, 500));
    Json(json!({
        "datasets": [
            {"id": "river_water_level",
             "name_zh": "河川/區排水位歷線（本機累積快照）",
             "name_en": "River/drainage water-level series (locally accumulated snapshots)",
             "unit": "m",
             "status": if coverage["stations_with_2plus_points"].as_u64().unwrap_or(0) > 0 { "ok" } else { "cannot_judge" },
             "coverage": coverage,
             "query": "/api/timeseries?station_id=<id>",
             "csv": "/api/timeseries.csv?station_id=<id>",
             "source_zh": TS_SOURCE_ZH, "source_en": TS_SOURCE_EN},
            {"id": "urban_flood_sensors",
             "name_zh": "都市淹水感知器歷線",
             "name_en": "Urban flood-sensor series",
             "unit": "m", "status": "cannot_judge",
             "reason": "requires_member_not_connected",
             "note_zh": "IoW 都市淹水感知器需會員，未串接；無歷線，不假造。",
             "note_en": "WRA IoW urban flood sensors require membership and are not connected; no series is fabricated."},
            {"id": "ncdr_alerts",
             "name_zh": "NCDR 警戒歷線",
             "name_en": "NCDR alert series",
             "unit": null, "status": "cannot_judge",
             "reason": "latest_feed_only_no_history_archive",
             "note_zh": "NCDR feed 僅提供即時警戒，無歷史封存串接。",
             "note_en": "The NCDR feed provides current alerts only; no history archive is connected."},
        ],
        "series_index_total": total_index,
        "series_index_returned": index.len(),
        "series_index": index,
        "upstream_available": bundle.is_some(),
        "stale": stale,
        "disclaimer_zh": DISCLAIMER_ZH,
        "disclaimer_en": DISCLAIMER_EN,
    }))
    .into_response()
}

async fn timeseries_csv(State(app): State<App>, Query(q): Query<TimeseriesQ>) -> Response {
    let sid = q.station_id.as_deref().unwrap_or("").trim().to_string();
    if !valid_id(&sid) {
        return err_json(StatusCode::BAD_REQUEST, "station_id required");
    }
    let bundle = load_stations(&app).await.ok();
    let current = bundle.as_ref().and_then(|b| {
        b.stations
            .iter()
            .find(|s| s.station_id == sid)
            .and_then(|s| parse_iso8601_epoch(&s.timestamp).zip(s.value_m))
    });
    let (pts, _excluded) = series_points(&app, &sid, current);
    let mut out = String::from("station_id,epoch,time_taipei,value_m,source\n");
    for (ts, v) in &pts {
        out.push_str(&format!(
            "{},{},{},{},local_snapshot_iow_realtime\n",
            csv_escape(&sid),
            ts,
            epoch_to_iso_taipei(*ts),
            v
        ));
    }
    csv_response("timeseries.csv", out)
}

async fn indicators(State(app): State<App>, Query(q): Query<StationQ>) -> Response {
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let filtered = filter_stations(&bundle.stations, &q);
    let items: Vec<Value> = filtered.iter().map(|s| enrich(&app, s, &demo, &imap)).collect();
    let total = items.len();
    let count_by = |key: &str| -> HashMap<String, usize> {
        let mut m = HashMap::new();
        for v in &items {
            *m.entry(v[key].as_str().unwrap_or("unknown").to_string()).or_insert(0usize) += 1;
        }
        m
    };
    let levels = count_by("level");
    let bases = count_by("level_basis");
    let reasons = count_by("level_reason");
    let trends = count_by("trend");
    let get = |m: &HashMap<String, usize>, k: &str| m.get(k).copied().unwrap_or(0);
    let with_value = items.iter().filter(|v| !v["value_m"].is_null()).count();
    let valid_value = items
        .iter()
        .filter(|v| v["value_m"].as_f64().map(valid_series_value).unwrap_or(false))
        .count();
    let fresh_1h = items.iter().filter(|v| v["fresh_1h"] == json!(true)).count();
    let fresh_3h = items
        .iter()
        .filter(|v| v["age_secs"].as_i64().map(|a| a.abs() <= 3 * 3600).unwrap_or(false))
        .count();
    let no_timestamp = items.iter().filter(|v| v["timestamp"].is_null()).count();
    let excluded_measurements: usize = filtered.iter().map(|s| s.anomaly_count).sum();
    let stations_with_excluded = filtered.iter().filter(|s| s.anomaly_count > 0).count();
    let suspect_current = items
        .iter()
        .filter(|v| {
            v["value_m"].as_f64().map(|x| !valid_series_value(x)).unwrap_or(false)
        })
        .count();
    let imported = get(&bases, "imported");
    let mut classified: Vec<&Value> =
        items.iter().filter(|v| v["level"] != "unknown").collect();
    classified.sort_by(|a, b| {
        b["ratio_to_warning"].as_f64().unwrap_or(-1.0)
            .partial_cmp(&a["ratio_to_warning"].as_f64().unwrap_or(-1.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let highest_ratio = classified.first().map(|v| (*v).clone());
    let highest_value = items
        .iter()
        .filter(|v| v["value_m"].as_f64().map(valid_series_value).unwrap_or(false))
        .max_by(|a, b| {
            a["value_m"].as_f64().unwrap_or(f64::NEG_INFINITY)
                .partial_cmp(&b["value_m"].as_f64().unwrap_or(f64::NEG_INFINITY))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .cloned();
    let mut rising: Vec<Value> = items
        .iter()
        .filter(|v| v["trend"] == "rising")
        .cloned()
        .collect();
    rising.sort_by(|a, b| {
        b["trend_delta_m"].as_f64().unwrap_or(0.0)
            .partial_cmp(&a["trend_delta_m"].as_f64().unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rising.truncate(5);
    let latest = items.iter().filter_map(|v| v["timestamp"].as_str()).max().unwrap_or("").to_string();
    let coverage = snapshot_coverage(&app);
    Json(json!({
        "generated_epoch": now_epoch(),
        "generated_time": epoch_to_iso_taipei(now_epoch()),
        "source": "經濟部水利署水資源物聯網 IoW 河川/區排水位站 (iot.wra.gov.tw)",
        "upstream_url": IOW_RIVER,
        "filter": {"county": q.county, "q": q.q},
        "total_stations": total,
        "levels": {"normal": get(&levels,"normal"), "watch": get(&levels,"watch"),
            "warning": get(&levels,"warning"), "danger": get(&levels,"danger"),
            "unknown": get(&levels,"unknown")},
        "level_basis": {"imported": imported, "demo": get(&bases,"demo"), "none": get(&bases,"none")},
        "level_reasons": reasons,
        "official_alert_judgement": if total > 0 && imported == total {
            "imported_thresholds_only_not_official_publication"
        } else { "cannot_judge" },
        "official_note_zh": "無匯入官方警戒值覆蓋全體測站時，官方警戒判讀為 cannot_judge；demo 分級僅為示範，不得標示安全或冒充官方警戒。",
        "official_note_en": "Unless imported authority thresholds cover every station, official alert judgement is cannot_judge; demo levels are illustrative only and must not be shown as safe or as official warnings.",
        "imported_threshold_stations": imported,
        "imported_threshold_coverage_pct": pct(imported, total),
        "demo_thresholds": {"watch": demo.watch, "warning": demo.warning, "danger": demo.danger},
        "completeness": {
            "with_value": with_value, "with_value_pct": pct(with_value, total),
            "valid_value": valid_value, "valid_value_pct": pct(valid_value, total),
            "no_value": total - with_value, "no_timestamp": no_timestamp,
        },
        "freshness": {
            "fresh_1h": fresh_1h, "fresh_1h_pct": pct(fresh_1h, total),
            "fresh_3h": fresh_3h, "fresh_3h_pct": pct(fresh_3h, total),
            "stale_over_3h": get(&reasons, "stale_over_3h"),
            "latest_timestamp": if latest.is_empty() { Value::Null } else { json!(latest) },
        },
        "anomalies": {
            "excluded_sentinel_or_extreme_measurements": excluded_measurements,
            "stations_with_excluded_measurements": stations_with_excluded,
            "suspect_current_values": suspect_current,
            "excluded_snapshot_points": coverage["excluded_anomaly_points"],
            "rule_zh": "sentinel（<=-999，如 -9999/-999998）、<= -10 m 或 >= 10000 m 排除並計數，不內插。",
            "rule_en": "Sentinels (<=-999, e.g. -9999/-999998), values <= -10 m or >= 10000 m are excluded and counted, never interpolated.",
        },
        "highest_ratio_to_warning": highest_ratio,
        "highest_value_station": highest_value,
        "highest_value_judgement": "cannot_judge",
        "highest_value_note_zh": "測值混相對水深與絕對高程基準，跨站最高值排名無法判讀（cannot_judge）；請以 highest_ratio_to_warning（已判讀站）為參考，且 demo 依據非官方。",
        "highest_value_note_en": "Values mix relative-depth and absolute-elevation datums, so a cross-station highest-value ranking is cannot_judge; use highest_ratio_to_warning (classified stations) as reference only, and demo basis is not official.",
        "trends": {"rising": get(&trends,"rising"), "falling": get(&trends,"falling"),
            "stable": get(&trends,"stable"), "unknown": get(&trends,"unknown")},
        "top_rising": rising,
        "snapshot_coverage": coverage,
        "stale": bundle.stale,
        "cache_age_secs": bundle.cache_age_secs,
        "disclaimer_zh": DISCLAIMER_ZH,
        "disclaimer_en": DISCLAIMER_EN,
    }))
    .into_response()
}

// ---------- CSV export ----------

fn csv_escape(s: &str) -> String {
    let mut v = s.replace('"', "\"\"");
    if v.starts_with(['=', '+', '@']) {
        v = format!("'{v}");
    }
    format!("\"{v}\"")
}

fn stations_csv(items: &[Value]) -> String {
    let mut out = String::from(
        "station_id,name,county,town,basin,lat,lon,value_m,timestamp,level,level_basis,level_reason,ratio_to_warning,trend,trend_delta_m\n",
    );
    for v in items {
        let f = |k: &str| match &v[k] {
            Value::String(s) => csv_escape(s),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            f("station_id"), f("name"), f("county_short"), f("town"), f("basin"),
            f("lat"), f("lon"), f("value_m"), f("timestamp"), f("level"),
            f("level_basis"), f("level_reason"), f("ratio_to_warning"), f("trend"),
            f("trend_delta_m")
        ));
    }
    out
}

fn csv_response(name: &str, body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
        ],
        body,
    )
        .into_response()
}

async fn export_stations(State(app): State<App>, Query(q): Query<StationQ>) -> Response {
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let want = q.level.as_deref().unwrap_or("").trim().to_string();
    let items: Vec<Value> = filter_stations(&bundle.stations, &q)
        .into_iter()
        .map(|s| enrich(&app, s, &demo, &imap))
        .filter(|v| want.is_empty() || v["level"].as_str() == Some(want.as_str()))
        .collect();
    csv_response("stations.csv", stations_csv(&items))
}

async fn export_warnings(State(app): State<App>, Query(q): Query<StationQ>) -> Response {
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let items: Vec<Value> = filter_stations(&bundle.stations, &q)
        .into_iter()
        .map(|s| enrich(&app, s, &demo, &imap))
        .filter(|v| matches!(v["level"].as_str(), Some("watch" | "warning" | "danger")))
        .collect();
    csv_response("warnings.csv", stations_csv(&items))
}

async fn export_trend(State(app): State<App>, Query(q): Query<TrendQ>) -> Response {
    let sid = q.station_id.as_deref().unwrap_or("").trim().to_string();
    if !valid_id(&sid) {
        return err_json(StatusCode::BAD_REQUEST, "station_id required");
    }
    let bundle = load_stations(&app).await.ok();
    let current = bundle.as_ref().and_then(|b| {
        b.stations
            .iter()
            .find(|s| s.station_id == sid)
            .and_then(|s| parse_iso8601_epoch(&s.timestamp).zip(s.value_m))
    });
    let pts = station_points(&app, &sid, current);
    let mut out = String::from("station_id,epoch,value_m,source\n");
    for (ts, v) in &pts {
        out.push_str(&format!("{},{},{},local_snapshot\n", csv_escape(&sid), ts, v));
    }
    csv_response("trend.csv", out)
}

// ---------- CSV parsing / import sanitization ----------

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    row.push(field.trim().to_string());
                    field = String::new();
                }
                '\n' => {
                    row.push(field.trim().to_string());
                    field = String::new();
                    if row.iter().any(|f| !f.is_empty()) {
                        rows.push(row);
                    }
                    row = Vec::new();
                }
                '\r' => {}
                _ => field.push(c),
            }
        }
    }
    row.push(field.trim().to_string());
    if row.iter().any(|f| !f.is_empty()) {
        rows.push(row);
    }
    rows
}

fn col_index(header: &[String], names: &[&str]) -> Option<usize> {
    header.iter().position(|h| {
        let hl = h.to_ascii_lowercase();
        names.iter().any(|n| hl == *n || h == n)
    })
}

fn parse_threshold_csv(text: &str) -> Result<(Vec<ImportedThreshold>, usize), String> {
    let rows = parse_csv(text);
    if rows.len() < 2 {
        return Err("CSV needs a header row and at least one data row".into());
    }
    let header = &rows[0];
    let dropped_pii = header.iter().filter(|h| is_pii_column(h)).count();
    let i_id = col_index(header, &["station_id", "id", "站號"]).ok_or("missing station_id column")?;
    let i_watch = col_index(header, &["watch", "注意", "level_watch"]).ok_or("missing watch column")?;
    let i_warn = col_index(header, &["warning", "警戒", "level1", "level_1"]).ok_or("missing warning column")?;
    let i_danger = col_index(header, &["danger", "危險", "level2", "level_2"]).ok_or("missing danger column")?;
    let i_source = col_index(header, &["source", "來源"]);
    let mut out = Vec::new();
    for r in rows.iter().skip(1).take(MAX_ROWS) {
        let get = |i: usize| r.get(i).cloned().unwrap_or_default();
        let station_id = get(i_id);
        if !valid_id(&station_id) {
            continue;
        }
        let (Ok(watch), Ok(warning), Ok(danger)) = (
            get(i_watch).parse::<f64>(),
            get(i_warn).parse::<f64>(),
            get(i_danger).parse::<f64>(),
        ) else {
            continue;
        };
        let t = Thresholds { watch, warning, danger };
        if !t.valid() {
            continue;
        }
        out.push(ImportedThreshold {
            station_id,
            watch,
            warning,
            danger,
            source: clean_text(&i_source.map(get).unwrap_or_default(), 120),
        });
    }
    if out.is_empty() {
        return Err("no valid threshold rows (need station_id and watch<warning<danger)".into());
    }
    Ok((out, dropped_pii))
}

fn sensor_from_fields(
    id: &str,
    name: &str,
    county: &str,
    town: &str,
    lat: Option<f64>,
    lon: Option<f64>,
    depth_m: Option<f64>,
    timestamp: &str,
    demo: bool,
    source: &str,
) -> Option<FloodSensor> {
    if !valid_id(id) {
        return None;
    }
    Some(FloodSensor {
        id: id.to_string(),
        name: clean_text(name, 80),
        county: clean_text(county, 30),
        town: clean_text(town, 30),
        lat: lat.filter(|v| (-90.0..=90.0).contains(v) && *v != 0.0),
        lon: lon.filter(|v| (-180.0..=180.0).contains(v) && *v != 0.0),
        depth_m: depth_m.filter(|v| v.is_finite() && *v >= 0.0 && *v < 100.0),
        timestamp: clean_text(timestamp, 40),
        demo,
        source: clean_text(source, 120),
    })
}

fn parse_flood_csv(text: &str) -> Result<(Vec<FloodSensor>, usize), String> {
    let rows = parse_csv(text);
    if rows.len() < 2 {
        return Err("CSV needs a header row and at least one data row".into());
    }
    let header = &rows[0];
    let dropped_pii = header.iter().filter(|h| is_pii_column(h)).count();
    let i_id = col_index(header, &["id", "sensor_id", "station_id", "編號"]).ok_or("missing id column")?;
    let i_name = col_index(header, &["name", "站名", "名稱"]);
    let i_county = col_index(header, &["county", "縣市"]);
    let i_town = col_index(header, &["town", "鄉鎮", "區"]);
    let i_lat = col_index(header, &["lat", "latitude", "緯度"]);
    let i_lon = col_index(header, &["lon", "lng", "longitude", "經度"]);
    let i_depth = col_index(header, &["depth_m", "depth", "淹水深度_m", "水深_m"]);
    let i_depth_cm = col_index(header, &["depth_cm", "淹水深度_cm", "水深_cm"]);
    let i_ts = col_index(header, &["timestamp", "time", "時間"]);
    let mut out = Vec::new();
    for r in rows.iter().skip(1).take(MAX_ROWS) {
        let get = |i: Option<usize>| i.and_then(|i| r.get(i).cloned()).unwrap_or_default();
        let depth = get(i_depth)
            .parse::<f64>()
            .ok()
            .or_else(|| get(i_depth_cm).parse::<f64>().ok().map(|cm| cm / 100.0));
        if let Some(s) = sensor_from_fields(
            &get(Some(i_id)),
            &get(i_name),
            &get(i_county),
            &get(i_town),
            get(i_lat).parse().ok(),
            get(i_lon).parse().ok(),
            depth,
            &get(i_ts),
            false,
            "csv-import",
        ) {
            out.push(s);
        }
    }
    if out.is_empty() {
        return Err("no valid sensor rows".into());
    }
    Ok((out, dropped_pii))
}

fn parse_flood_geojson(text: &str) -> Result<(Vec<FloodSensor>, usize), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("invalid GeoJSON: {e}"))?;
    let features = v["features"].as_array().ok_or("GeoJSON needs a features array")?;
    let mut dropped_pii = 0usize;
    let mut out = Vec::new();
    for (idx, f) in features.iter().take(MAX_ROWS).enumerate() {
        let props = f["properties"].as_object().cloned().unwrap_or_default();
        dropped_pii += props.keys().filter(|k| is_pii_column(k)).count();
        let get_s = |names: &[&str]| -> String {
            for n in names {
                if let Some(s) = props.get(*n).and_then(|x| x.as_str()) {
                    return s.to_string();
                }
                if let Some(n2) = props.get(*n).and_then(|x| x.as_f64()) {
                    return n2.to_string();
                }
            }
            String::new()
        };
        let coords = f["geometry"]["coordinates"].as_array();
        let lon = coords.and_then(|c| c.first()).and_then(|x| x.as_f64());
        let lat = coords.and_then(|c| c.get(1)).and_then(|x| x.as_f64());
        let id_raw = get_s(&["id", "sensor_id", "station_id"]);
        let id = if valid_id(&id_raw) { id_raw } else { format!("geojson-{idx}") };
        let depth = props
            .get("depth_m")
            .and_then(|x| x.as_f64())
            .or_else(|| props.get("depth_cm").and_then(|x| x.as_f64()).map(|cm| cm / 100.0));
        if let Some(s) = sensor_from_fields(
            &id,
            &get_s(&["name", "站名"]),
            &get_s(&["county", "縣市"]),
            &get_s(&["town", "鄉鎮"]),
            lat,
            lon,
            depth,
            &get_s(&["timestamp", "time"]),
            false,
            "geojson-import",
        ) {
            out.push(s);
        }
    }
    if out.is_empty() {
        return Err("no valid sensor features".into());
    }
    Ok((out, dropped_pii))
}

fn demo_flood_sensors() -> Vec<FloodSensor> {
    // Synthetic demo points, clearly flagged demo=true. Not real sensors.
    let rows = [
        ("demo-flood-1", "示範淹水感測 A（合成）", "桃園市", "桃園區", 24.9936, 121.3010, 0.04),
        ("demo-flood-2", "示範淹水感測 B（合成）", "桃園市", "中壢區", 24.9536, 121.2255, 0.16),
        ("demo-flood-3", "示範淹水感測 C（合成）", "新北市", "板橋區", 25.0110, 121.4657, 0.34),
        ("demo-flood-4", "示範淹水感測 D（合成）", "臺南市", "永康區", 23.0300, 120.2600, 0.58),
        ("demo-flood-5", "示範淹水感測 E（合成）", "高雄市", "岡山區", 22.7960, 120.2950, 0.02),
        ("demo-flood-6", "示範淹水感測 F（合成）", "臺中市", "大里區", 24.0980, 120.6850, 0.22),
    ];
    rows.iter()
        .filter_map(|(id, name, county, town, lat, lon, d)| {
            sensor_from_fields(id, name, county, town, Some(*lat), Some(*lon), Some(*d), "", true, "demo-synthetic")
        })
        .collect()
}

// ---------- thresholds / flood / subscriptions APIs ----------

#[derive(Deserialize)]
struct ImportBody {
    content: Option<String>,
    format: Option<String>,
    mode: Option<String>,
    demo: Option<bool>,
}

async fn list_thresholds(State(app): State<App>) -> Response {
    let items = app.thresholds.lock().unwrap().clone();
    Json(json!({"total": items.len(), "thresholds": items})).into_response()
}

async fn import_thresholds(State(app): State<App>, Json(body): Json<ImportBody>) -> Response {
    let content = body.content.unwrap_or_default();
    if content.len() > MAX_IMPORT_BYTES {
        return err_json(StatusCode::PAYLOAD_TOO_LARGE, "import exceeds 512KB");
    }
    let (rows, dropped) = match parse_threshold_csv(&content) {
        Ok(v) => v,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, &e),
    };
    let mut store = app.thresholds.lock().unwrap();
    if body.mode.as_deref() == Some("append") {
        for r in &rows {
            store.retain(|t| t.station_id != r.station_id);
            store.push(r.clone());
        }
    } else {
        *store = rows.clone();
    }
    store.truncate(MAX_ROWS);
    let total = store.len();
    let copy = store.clone();
    drop(store);
    save_json(&app.state_dir, "thresholds.json", &copy);
    Json(json!({"imported": rows.len(), "total": total, "dropped_pii_columns": dropped})).into_response()
}

async fn clear_thresholds(State(app): State<App>) -> Response {
    let mut store = app.thresholds.lock().unwrap();
    store.clear();
    drop(store);
    save_json(&app.state_dir, "thresholds.json", &Vec::<ImportedThreshold>::new());
    Json(json!({"total": 0})).into_response()
}

fn flood_json(s: &FloodSensor) -> Value {
    json!({
        "id": s.id, "name": s.name, "county": s.county, "town": s.town,
        "lat": s.lat, "lon": s.lon, "depth_m": s.depth_m,
        "timestamp": s.timestamp, "demo": s.demo, "source": s.source,
        "level": flood_level(s.depth_m).as_str(),
        "level_basis": "demo",
    })
}

async fn list_flood(State(app): State<App>) -> Response {
    let items = app.flood.lock().unwrap().clone();
    Json(json!({
        "upstream": {
            "name": "WRA IoW urban flood sensors (uswg)",
            "url": IOW_FLOOD,
            "status": "requires-member",
            "note_zh": "需會員，未串接（2026-12-25 實測 HTTP 401）；下方為匯入/示範資料，非即時感測值。",
            "note_en": "Membership required, not connected (HTTP 401 verified 2026-12-25); below is imported/demo data, not live sensor values.",
        },
        "total": items.len(),
        "demo_thresholds_m": {"watch": 0.1, "warning": 0.3, "danger": 0.5},
        "sensors": items.iter().map(flood_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn import_flood(State(app): State<App>, Json(body): Json<ImportBody>) -> Response {
    let (rows, dropped) = if body.demo.unwrap_or(false) {
        (demo_flood_sensors(), 0)
    } else {
        let content = body.content.unwrap_or_default();
        if content.len() > MAX_IMPORT_BYTES {
            return err_json(StatusCode::PAYLOAD_TOO_LARGE, "import exceeds 512KB");
        }
        let parsed = if body.format.as_deref() == Some("geojson") {
            parse_flood_geojson(&content)
        } else {
            parse_flood_csv(&content)
        };
        match parsed {
            Ok(v) => v,
            Err(e) => return err_json(StatusCode::BAD_REQUEST, &e),
        }
    };
    let mut store = app.flood.lock().unwrap();
    if body.mode.as_deref() == Some("append") {
        for r in &rows {
            store.retain(|t| t.id != r.id);
            store.push(r.clone());
        }
    } else {
        *store = rows.clone();
    }
    store.truncate(MAX_ROWS);
    let total = store.len();
    let copy = store.clone();
    drop(store);
    save_json(&app.state_dir, "flood_sensors.json", &copy);
    Json(json!({"imported": rows.len(), "total": total, "dropped_pii_columns": dropped})).into_response()
}

async fn clear_flood(State(app): State<App>) -> Response {
    let mut store = app.flood.lock().unwrap();
    store.clear();
    drop(store);
    save_json(&app.state_dir, "flood_sensors.json", &Vec::<FloodSensor>::new());
    Json(json!({"total": 0})).into_response()
}

#[derive(Deserialize)]
struct SubscriptionBody {
    county: Option<String>,
    station_id: Option<String>,
    min_level: Option<String>,
    channel: Option<String>,
    note: Option<String>,
}

async fn list_subscriptions(State(app): State<App>) -> Response {
    let items = app.subscriptions.lock().unwrap().clone();
    Json(json!({
        "total": items.len(),
        "demo": true,
        "note_zh": "訂閱規則示範：僅本機儲存，未實際推播（未接 Telegram/簡訊）。",
        "note_en": "Demo subscription rules: stored locally only, no actual push (no Telegram/SMS connected).",
        "subscriptions": items,
    }))
    .into_response()
}

async fn create_subscription(State(app): State<App>, Json(body): Json<SubscriptionBody>) -> Response {
    let min_level = body.min_level.unwrap_or_else(|| "warning".into());
    if !matches!(min_level.as_str(), "watch" | "warning" | "danger") {
        return err_json(StatusCode::BAD_REQUEST, "min_level must be watch|warning|danger");
    }
    let channel = body.channel.unwrap_or_else(|| "local-test".into());
    if !matches!(channel.as_str(), "local-test" | "telegram-demo-not-connected" | "sms-demo-not-connected") {
        return err_json(StatusCode::BAD_REQUEST, "channel must be a demo channel");
    }
    let station_id = clean_text(&body.station_id.unwrap_or_default(), 64);
    if !station_id.is_empty() && !valid_id(&station_id) {
        return err_json(StatusCode::BAD_REQUEST, "invalid station_id");
    }
    let mut store = app.subscriptions.lock().unwrap();
    if store.len() >= MAX_SUBSCRIPTIONS {
        return err_json(StatusCode::BAD_REQUEST, "subscription limit reached (100)");
    }
    let sub = Subscription {
        id: format!("sub-{}-{}", now_epoch(), store.len() + 1),
        county: clean_text(&body.county.unwrap_or_default(), 30),
        station_id,
        min_level,
        channel,
        note: clean_text(&body.note.unwrap_or_default(), 120),
        created_at: now_epoch(),
    };
    store.push(sub.clone());
    let copy = store.clone();
    drop(store);
    save_json(&app.state_dir, "subscriptions.json", &copy);
    (StatusCode::CREATED, Json(json!({"subscription": sub, "demo": true, "pushed": false}))).into_response()
}

async fn delete_subscription(State(app): State<App>, Path(id): Path<String>) -> Response {
    if !valid_id(&id) {
        return err_json(StatusCode::BAD_REQUEST, "invalid id");
    }
    let mut store = app.subscriptions.lock().unwrap();
    let before = store.len();
    store.retain(|s| s.id != id);
    let removed = before - store.len();
    let copy = store.clone();
    drop(store);
    save_json(&app.state_dir, "subscriptions.json", &copy);
    Json(json!({"removed": removed})).into_response()
}

async fn test_subscriptions(State(app): State<App>, Query(q): Query<StationQ>) -> Response {
    let bundle = match load_stations(&app).await {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, &format!("upstream fetch failed: {e}")),
    };
    let demo = demo_thresholds(&q);
    let imap = imported_map(&app);
    let items: Vec<Value> = bundle.stations.iter().map(|s| enrich(&app, s, &demo, &imap)).collect();
    let subs = app.subscriptions.lock().unwrap().clone();
    let results: Vec<Value> = subs
        .iter()
        .map(|sub| {
            let min_rank = Level::parse(&sub.min_level).map(|l| l.rank()).unwrap_or(2);
            let matched: Vec<Value> = items
                .iter()
                .filter(|v| {
                    let rank = Level::parse(v["level"].as_str().unwrap_or("")).map(|l| l.rank()).unwrap_or(-1);
                    rank >= min_rank
                        && (sub.county.is_empty()
                            || v["county"].as_str() == Some(sub.county.as_str())
                            || v["county_short"].as_str() == Some(sub.county.as_str()))
                        && (sub.station_id.is_empty() || v["station_id"].as_str() == Some(sub.station_id.as_str()))
                })
                .take(20)
                .cloned()
                .collect();
            json!({
                "subscription_id": sub.id,
                "channel": sub.channel,
                "matched_count": matched.len(),
                "matched_sample": matched,
                "pushed": false,
                "note": "local test only; no Telegram/SMS push was sent",
            })
        })
        .collect();
    Json(json!({"demo": true, "pushed": false, "results": results})).into_response()
}

// ---------- classify demo / sources / health ----------

#[derive(Deserialize)]
struct ClassifyBody {
    value_m: Option<f64>,
    watch: Option<f64>,
    warning: Option<f64>,
    danger: Option<f64>,
}

async fn classify_api(Json(body): Json<ClassifyBody>) -> Response {
    let d = Thresholds::default();
    let t = Thresholds {
        watch: body.watch.unwrap_or(d.watch),
        warning: body.warning.unwrap_or(d.warning),
        danger: body.danger.unwrap_or(d.danger),
    };
    if !t.valid() {
        return err_json(StatusCode::BAD_REQUEST, "thresholds must satisfy watch<warning<danger");
    }
    let (level, basis, reason) = classify(body.value_m, Some(0), None, &t);
    Json(json!({
        "value_m": body.value_m,
        "demo_thresholds": {"watch": t.watch, "warning": t.warning, "danger": t.danger},
        "level": level.as_str(), "level_basis": basis, "level_reason": reason,
        "disclaimer_zh": DISCLAIMER_ZH, "disclaimer_en": DISCLAIMER_EN,
    }))
    .into_response()
}

async fn sources(State(app): State<App>) -> Response {
    let river = load_stations(&app).await;
    let (river_ok, river_n, river_latest, river_stale) = match &river {
        Ok(b) => (
            true,
            b.stations.len(),
            b.stations.iter().map(|s| s.timestamp.as_str()).max().unwrap_or("").to_string(),
            b.stale,
        ),
        Err(_) => (false, 0, String::new(), false),
    };
    let ncdr_count = match fetch_cached(&app, NCDR_FEED).await {
        Ok((body, _, _, _)) => parse_ncdr_feed(&body).len(),
        Err(_) => 0,
    };
    let flood_status = curl_status(IOW_FLOOD).await;
    Json(json!({
        "service": "taiwan-water-level-alert",
        "version": env!("CARGO_PKG_VERSION"),
        "cache_ttl_secs": CACHE_TTL_SECS,
        "sources": [
            {
                "id": "iow-river",
                "name_zh": "水利署 IoW 河川/區排水位",
                "name_en": "WRA IoW river/drainage water level",
                "upstream_url": IOW_RIVER, "auth": "none",
                "status": if river_ok { "ok" } else { "error" },
                "count": river_n,
                "latest_timestamp": if river_latest.is_empty() { Value::Null } else { json!(river_latest) },
                "stale": river_stale,
                "note_zh": "上游不含警戒水位；測值混相對水深與絕對高程基準。",
                "note_en": "Upstream has no alert thresholds; values mix relative-depth and absolute-elevation datums.",
            },
            {
                "id": "ncdr-alerts",
                "name_zh": "NCDR 即時防災警戒",
                "name_en": "NCDR realtime disaster alerts",
                "upstream_url": NCDR_FEED, "auth": "none",
                "status": if ncdr_count > 0 { "ok" } else { "error" },
                "count": ncdr_count,
            },
            {
                "id": "iow-flood-sensors",
                "name_zh": "水利署 IoW 都市淹水感知器",
                "name_en": "WRA IoW urban flood sensors",
                "upstream_url": IOW_FLOOD, "auth": "member",
                "status": "requires-member",
                "http_status_probe": flood_status,
                "count": 0,
                "note_zh": "需會員，未串接；不繞過登入/驗證。淹水感測改以 CSV/GeoJSON 匯入與示範資料呈現。",
                "note_en": "Membership required, not connected; no login bypass. Flood sensors are shown via CSV/GeoJSON import and demo data.",
            },
        ],
        "disclaimer_zh": DISCLAIMER_ZH,
        "disclaimer_en": DISCLAIMER_EN,
    }))
    .into_response()
}

async fn health() -> Response {
    Json(json!({
        "status": "ok",
        "service": "taiwan-water-level-alert",
        "version": env!("CARGO_PKG_VERSION"),
    }))
    .into_response()
}

// ---------- systemd socket activation + idle auto-exit (house pattern) ----------

static LAST_ACTIVITY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn idle_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn track_activity(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    LAST_ACTIVITY.store(idle_now_secs(), std::sync::atomic::Ordering::Relaxed);
    next.run(req).await
}

fn spawn_idle_exit() {
    LAST_ACTIVITY.store(idle_now_secs(), std::sync::atomic::Ordering::Relaxed);
    let timeout: u64 = std::env::var("IDLE_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    if timeout == 0 {
        return;
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(timeout.min(5).max(1)));
        let last = LAST_ACTIVITY.load(std::sync::atomic::Ordering::Relaxed);
        if idle_now_secs().saturating_sub(last) >= timeout {
            println!("idle timeout ({timeout}s) reached, exiting");
            std::process::exit(0);
        }
    });
}

async fn make_listener(addr: &str) -> std::io::Result<tokio::net::TcpListener> {
    let listen_fds: i32 = std::env::var("LISTEN_FDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if listen_fds >= 1 {
        use std::os::unix::io::FromRawFd;
        let std_listener = unsafe { std::net::TcpListener::from_raw_fd(3) };
        std_listener.set_nonblocking(true)?;
        tokio::net::TcpListener::from_std(std_listener)
    } else {
        tokio::net::TcpListener::bind(&addr).await
    }
}

#[tokio::main]
async fn main() {
    let state_dir = PathBuf::from(std::env::var("STATE_DIR").unwrap_or_else(|_| "data".into()));
    let _ = std::fs::create_dir_all(&state_dir);
    let app_state = App {
        cache: Arc::new(Mutex::new(HashMap::new())),
        thresholds: Arc::new(Mutex::new(load_json(&state_dir, "thresholds.json"))),
        flood: Arc::new(Mutex::new(load_json(&state_dir, "flood_sensors.json"))),
        subscriptions: Arc::new(Mutex::new(load_json(&state_dir, "subscriptions.json"))),
        snapshots: Arc::new(Mutex::new(load_json(&state_dir, "snapshots.json"))),
        state_dir,
    };
    let app = Router::new()
        .route("/", get(|| async { Html(INDEX) }))
        .route("/api/health", get(health))
        .route("/api/sources", get(sources))
        .route("/api/dashboard", get(dashboard))
        .route("/api/stations", get(stations_api))
        .route("/api/stations.geojson", get(stations_geojson))
        .route("/api/warning-stations", get(warning_stations))
        .route("/api/ncdr", get(ncdr))
        .route("/api/trend", get(trend))
        .route("/api/timeseries", get(timeseries))
        .route("/api/timeseries.csv", get(timeseries_csv))
        .route("/api/export/timeseries.csv", get(timeseries_csv))
        .route("/api/indicators", get(indicators))
        .route("/api/export/stations.csv", get(export_stations))
        .route("/api/export/warnings.csv", get(export_warnings))
        .route("/api/export/trend.csv", get(export_trend))
        .route("/api/thresholds", get(list_thresholds).post(import_thresholds).delete(clear_thresholds))
        .route("/api/flood-sensors", get(list_flood).post(import_flood).delete(clear_flood))
        .route("/api/subscriptions", get(list_subscriptions).post(create_subscription))
        .route("/api/subscriptions/{id}", delete(delete_subscription))
        .route("/api/subscriptions/test", post(test_subscriptions))
        .route("/api/classify", post(classify_api))
        .with_state(app_state)
        .layer(axum::middleware::from_fn(track_activity));
    let port: u16 = std::env::var("PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(8917);
    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| format!("127.0.0.1:{port}"));
    println!("taiwan-water-level-alert listening on http://{addr}");
    let listener = match make_listener(&addr).await {
        Ok(v) => v,
        Err(e) => { eprintln!("error: cannot bind {addr}: {e} (address already in use or invalid; set PORT or BIND_ADDR to a free address)"); std::process::exit(1); }
    };
    spawn_idle_exit();
    if let Err(e) = axum::serve(listener, app).await { eprintln!("error: server failed: {e}"); std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_boundaries_demo() {
        let t = Thresholds::default(); // 1.5 / 2.5 / 3.5
        assert_eq!(classify(Some(1.49), Some(0), None, &t).0, Level::Normal);
        assert_eq!(classify(Some(1.5), Some(0), None, &t).0, Level::Watch);
        assert_eq!(classify(Some(2.5), Some(0), None, &t).0, Level::Warning);
        assert_eq!(classify(Some(3.5), Some(0), None, &t).0, Level::Danger);
        assert_eq!(classify(Some(0.5), Some(0), None, &t).1, "demo");
    }

    #[test]
    fn classify_unknown_not_safe() {
        let t = Thresholds::default();
        // Elevation-datum value without official threshold: unknown, not normal/danger.
        let (l, basis, reason) = classify(Some(35.4), Some(0), None, &t);
        assert_eq!(l, Level::Unknown);
        assert_eq!(basis, "none");
        assert_eq!(reason, "elevation_datum_no_official_threshold");
        assert_eq!(classify(None, Some(0), None, &t).0, Level::Unknown);
        assert_eq!(classify(Some(-999998.0), Some(0), None, &t).0, Level::Unknown);
        assert_eq!(classify(Some(0.5), Some(STALE_UNKNOWN_SECS + 1), None, &t).0, Level::Unknown);
        assert_eq!(classify(Some(0.5), None, None, &t).0, Level::Unknown);
    }

    #[test]
    fn classify_imported_overrides_elevation() {
        let t = Thresholds::default();
        let imp = ImportedThreshold {
            station_id: "S1".into(),
            watch: 34.0,
            warning: 35.0,
            danger: 36.0,
            source: "official-plan".into(),
        };
        let (l, basis, _) = classify(Some(35.4), Some(0), Some(&imp), &t);
        assert_eq!(l, Level::Warning);
        assert_eq!(basis, "imported");
        assert_eq!(classify(Some(36.0), Some(0), Some(&imp), &t).0, Level::Danger);
    }

    #[test]
    fn trend_directions() {
        assert_eq!(trend_of(&[(0, 1.0)]).0, "unknown");
        assert_eq!(trend_of(&[(0, 1.0), (1800, 1.2)]).0, "rising");
        assert_eq!(trend_of(&[(0, 1.2), (1800, 1.0)]).0, "falling");
        assert_eq!(trend_of(&[(0, 1.0), (1800, 1.03)]).0, "stable");
        assert_eq!(trend_of(&[(0, 1.0), (60, 2.0)]).0, "unknown"); // too close in time
    }

    #[test]
    fn flood_levels() {
        assert_eq!(flood_level(Some(0.05)), Level::Normal);
        assert_eq!(flood_level(Some(0.1)), Level::Watch);
        assert_eq!(flood_level(Some(0.3)), Level::Warning);
        assert_eq!(flood_level(Some(0.5)), Level::Danger);
        assert_eq!(flood_level(None), Level::Unknown);
        assert_eq!(flood_level(Some(-1.0)), Level::Unknown);
    }

    #[test]
    fn threshold_csv_import_sanitizes() {
        let csv = "station_id,watch,warning,danger,source,contact_phone\nS1,1,2,3,plan,0000000000\nBAD ID!,1,2,3,x,1\nS2,3,2,1,x,1\n";
        let (rows, dropped) = parse_threshold_csv(csv).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].station_id, "S1");
        assert_eq!(dropped, 1);
    }

    #[test]
    fn flood_csv_import_drops_pii_and_converts_cm() {
        let csv = "id,name,county,lat,lon,depth_cm,owner_phone,聯絡人姓名\nF1,站A,桃園市,25.0,121.3,35,0912,王小明\n";
        let (rows, dropped) = parse_flood_csv(csv).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].depth_m, Some(0.35));
        assert_eq!(dropped, 2);
        let s = serde_json::to_string(&rows[0]).unwrap();
        assert!(!s.contains("0912") && !s.contains("王小明"));
    }

    #[test]
    fn flood_geojson_import_drops_pii() {
        let gj = r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[121.3,25.0]},"properties":{"id":"F9","name":"站B","depth_m":0.6,"email":"redacted"}}]}"#;
        let (rows, dropped) = parse_flood_geojson(gj).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].lat, Some(25.0));
        assert_eq!(dropped, 1);
        assert!(!serde_json::to_string(&rows[0]).unwrap().contains("example.com"));
    }

    #[test]
    fn csv_escape_formula_guard() {
        assert_eq!(csv_escape("=SUM(A1)"), "\"'=SUM(A1)\"");
        assert_eq!(csv_escape("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn parse_stations_primary_measurement() {
        let body = r#"[{"StationId":"S1","Name":"測試站","CountyName":"臺灣省宜蘭縣","TownName":"宜蘭市","BasinName":"蘭陽溪","Latitude":24.7,"Longtiude":121.7,"AdminName":"機關","Measurements":[
            {"Name":"水位","Value":150,"SIUnit":"cm","TimeStamp":"2026-12-25T16:00:00+08:00","FullName":"inner"},
            {"Name":"24小時預測水位","Value":9.9,"SIUnit":"m","TimeStamp":"2026-12-25T16:00:00+08:00","FullName":"fc"},
            {"Name":"水位","Value":null,"SIUnit":"m","TimeStamp":"0001-01-01T00:00:00+00:00","FullName":"x"}
        ]}]"#;
        let st = parse_stations(body).unwrap();
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].value_m, Some(1.5));
        assert_eq!(st[0].county_short, "宜蘭縣");
    }

    #[test]
    fn anomalous_values_unknown_not_normal() {
        let t = Thresholds::default();
        for v in [-9999.0, -999998.0, -51.88, -10.0] {
            let (l, _, reason) = classify(Some(v), Some(0), None, &t);
            assert_eq!(l, Level::Unknown, "{v}");
            assert!(matches!(reason, "anomalous_value" | "no_valid_value"), "{v} {reason}");
        }
        assert!(!valid_series_value(-9999.0));
        assert!(!valid_series_value(-51.88));
        assert!(!valid_series_value(10000.0));
        assert!(valid_series_value(-1.5));
        assert!(valid_series_value(3177.9));
    }

    #[test]
    fn series_stats_and_iso() {
        let pts = vec![(0, 1.0), (3600, 2.0), (7200, 1.5)];
        let st = series_stats(&pts);
        assert_eq!(st["count"], 3);
        assert_eq!(st["min_m"], 1.0);
        assert_eq!(st["max_m"], 2.0);
        assert_eq!(st["latest_m"], 1.5);
        assert_eq!(st["span_secs"], 7200);
        assert_eq!(epoch_to_iso_taipei(0), "1970-01-01T08:00:00+08:00");
        assert_eq!(series_stats(&[])["count"], 0);
        assert_eq!(pct(1, 4), 25.0);
        assert_eq!(pct(1, 0), 0.0);
    }

    #[test]
    fn parse_stations_counts_sentinel_anomalies() {
        let body = r#"[{"StationId":"S1","Name":"x","CountyName":"宜蘭縣","Measurements":[
            {"Name":"水位","Value":-9999,"SIUnit":"m","TimeStamp":"2026-12-27T10:00:00+08:00"},
            {"Name":"水位(檢核後)","Value":-999998,"SIUnit":"m","TimeStamp":"2026-12-27T10:00:00+08:00"}
        ]}]"#;
        let st = parse_stations(body).unwrap();
        assert_eq!(st[0].value_m, None);
        assert_eq!(st[0].anomaly_count, 2);
    }

    #[test]
    fn demo_sensors_flagged() {
        let d = demo_flood_sensors();
        assert_eq!(d.len(), 6);
        assert!(d.iter().all(|s| s.demo));
    }
}
