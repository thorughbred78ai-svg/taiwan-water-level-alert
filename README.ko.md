# Taiwan Water-Level Alert — Levels and flood sensors, honestly labelled

## 개요(부분 번역)

이 문서는 요약 스텁입니다. 전체 내용은 README.md(번체 중국어/영어)가 정본이며, 미번역 부분은 그대로 표시합니다.

- Local / 本機: `http://127.0.0.1:8917` · MIT · HHHuang
- AI: `GET /api/ai/status`, `POST /api/ai/start|stop` (>=85C downshift, >=90C defer; unreadable = cannot_judge)
- Evidence/PMTiles: `GET /api/evidence` (cannot_judge if not integrated)
- Offline: local service starts offline; CDN/tiles/upstream need connectivity.
