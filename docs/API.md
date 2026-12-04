# Zenocast Remote Control API

Zenocast runs a small HTTP + WebSocket server for Stream Deck, Bitfocus Companion, score
tools and scripts. It runs at `http://127.0.0.1:4466` (loopback only) while the license
includes the Control API, and is configured in **Settings → Remote Control** (enable/disable,
port, access token).

How it works:

- Requests that change something (switch scene, start a stream…) are validated and **queued**;
  the studio executes them on its next frame through exactly the same code paths as the UI.
  The response says `"status": "queued"`.
- Status endpoints and WebSocket events report the studio's **real** state (the scene actually
  on program, whether a stream is actually running).
- Every route is available as `/api/v1/<route>` and, for older clients, `/<route>`.
- All responses are JSON.

## Authentication and security

A random 256-bit access token is generated on first run (Settings → Remote Control: copy or
regenerate). Send it with every request, including the WebSocket upgrade:

```http
Authorization: Bearer <token>
```

Requests without it get `401 {"error": "Unauthorized"}`. Query-string tokens are not
accepted (they leak into logs and history).

The API is for local tools, not web pages. To stop a malicious site from driving your show
through your browser, the server:

- rejects any request carrying browser markers (`Origin`, or `Sec-Fetch-Site` other than
  `none`) with `403`, and sends no CORS headers;
- accepts only `Host: 127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>` (blocks DNS
  rebinding);
- requires `Content-Type: application/json` on every POST (`415` otherwise);
- limits concurrent connections (32) and WebSocket clients (16).

## Endpoints

| Method | Route | Body | Effect |
| --- | --- | --- | --- |
| GET | `/api/v1/status` | – | Program scene, streaming/recording state, version |
| GET | `/api/v1/scenes` | – | Scene names in project order and the program scene |
| POST | `/api/v1/scene/switch` | `{"scene_name": "Live"}` | Takes the scene to program (with the active transition in Studio Mode). Unknown names return `404` with the list of scenes |
| POST | `/api/v1/transition` | `{"type": "cut"}` or `{"type": "auto"}` | Cut, or run the active transition from preview to program |
| POST | `/api/v1/stream/start`, `/api/v1/stream/stop` | – | Start/stop streaming to the configured service |
| POST | `/api/v1/record/start`, `/api/v1/record/stop` | – | Start/stop recording (timestamped file in the recordings folder) |
| POST | `/api/v1/data/set` | `{"path": "match.team1.score", "value": 2}` | Sets a live data value (applied immediately) |
| GET | `/api/v1/data/get?path=match.team1.score` | – | Reads a live data value (`404` if missing) |
| POST | `/api/v1/overlay/trigger` | `{"overlay_id": "lower_third", "action": "play_in"}` | Cues the overlay on air: `play_in`, `play_out` or `toggle` (same as Control Room → Graphics). Also stored as live data `overlays.<id>.last_action` and broadcast |

### Examples

```bash
curl http://127.0.0.1:4466/api/v1/status
curl -X POST http://127.0.0.1:4466/api/v1/scene/switch -d '{"scene_name":"Be Right Back"}'
curl -X POST http://127.0.0.1:4466/api/v1/data/set -d '{"path":"match.team1.score","value":2}'
curl -X POST http://127.0.0.1:4466/api/v1/record/start
```

## Live data and on-air text

Live data is the key/value store edited in the **Control Room**. Any Text source can show it
with `{placeholders}`, for example a scoreboard text of
`{match.team1.name}  {match.team1.score} : {match.team2.score}  {match.team2.name}`.
When a value changes (from the Control Room, the API, or a script) the text on air updates on
the next frame. Live data is saved with the project. Use `{{` and `}}` for literal braces.

The starter project uses `match.title`, `match.team1.name`, `match.team1.score`,
`match.team2.name` and `match.team2.score`.

## WebSocket events

Connect to `ws://127.0.0.1:4466/ws` with the `Authorization` header. Events are JSON text
frames of the form `{"event": "...", "data": {...}}`:

| Event | Data |
| --- | --- |
| `scene_change` | `{"scene": "Live"}`: the program scene changed |
| `scenes_changed` | `{"scenes": [...]}`: scenes were added, removed, renamed or reordered |
| `stream_status` | `{"streaming": true}` |
| `record_status` | `{"recording": false}` |
| `data_change` | `{"path": "...", "value": ...}`: a value was set through the API |
| `overlay_trigger` | `{"overlay_id": "...", "action": "..."}` |

## Bitfocus Companion / Stream Deck

Add an **HTTP: Generic** connection to `http://127.0.0.1:4466` with the headers
`Authorization: Bearer <token>` and `Content-Type: application/json`, and use POST actions, e.g.
**Score +1** → `/api/v1/data/set`, **Take Live scene** → `/api/v1/scene/switch`,
**Go live** → `/api/v1/stream/start`. Use the WebSocket for tally (`scene_change`,
`stream_status`, `record_status`).
