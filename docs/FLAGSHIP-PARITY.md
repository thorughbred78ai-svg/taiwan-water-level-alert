# Flagship parity (Batch A, 2026-12-31) — taiwan-water-level-alert

Creator: HHHuang. License: MIT.

- Theme: Primer tokens + Linear type/radius/shadow, day/night toggle
  (additive CSS/JS only; original layout and operations unchanged).
- Six-language UI: partial translation (AI card + main copy), labelled.
- Local AI: `GET /api/ai/status`, `POST /api/ai/start|stop` — gate only,
  shared Ollama untouched; load/temperature downshift (>=85C smaller
  model, >=90C inference deferred, no cloud escalation); unreadable
  load/temperature is `cannot_judge`, never idle/safe.
- Evidence: `GET /api/evidence`; PMTiles not integrated here =
  `cannot_judge`, never fabricated (GIS package: existing layers unchanged).
- Offline: local service starts offline; CDN/tiles/upstream realtime
  data need connectivity; stale/missing offline data is not a safety
  conclusion. No service worker unless stated elsewhere in this repo.
- Screenshot: exists (pre-revamp capture, not retaken this batch).
