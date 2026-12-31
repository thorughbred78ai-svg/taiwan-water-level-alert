# Taiwan Water-Level Alert — Levels and flood sensors, honestly labelled

## 概要（部分翻訳）

本書は要約スタブです。全文は README.md（繁体字中国語/英語）が正本であり、未翻訳部分はそのまま明示します。

- Local / 本機: `http://127.0.0.1:8917` · MIT · HHHuang
- AI: `GET /api/ai/status`, `POST /api/ai/start|stop` (>=85C downshift, >=90C defer; unreadable = cannot_judge)
- Evidence/PMTiles: `GET /api/evidence` (cannot_judge if not integrated)
- Offline: local service starts offline; CDN/tiles/upstream need connectivity.
