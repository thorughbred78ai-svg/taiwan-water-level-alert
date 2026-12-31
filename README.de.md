# Taiwan Water-Level Alert — Levels and flood sensors, honestly labelled

## Überblick (Teilübersetzung)

Dies ist eine Zusammenfassung. Maßgeblich ist README.md (Traditionelles Chinesisch / Englisch); Unübersetztes ist gekennzeichnet.

- Local / 本機: `http://127.0.0.1:8917` · MIT · HHHuang
- AI: `GET /api/ai/status`, `POST /api/ai/start|stop` (>=85C downshift, >=90C defer; unreadable = cannot_judge)
- Evidence/PMTiles: `GET /api/evidence` (cannot_judge if not integrated)
- Offline: local service starts offline; CDN/tiles/upstream need connectivity.
