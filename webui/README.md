# Lanista web UI

A small single-page app (Vite + React + TypeScript, no UI kit) for the Lanista API (`/api/v2`).

Pages: range overview (VMs, power, deploy/abort, testing mode, deploy logs), range builder (drag and drop), range config editor,
templates (list, build with optional packer `KEY=VALUE` vars, status, logs), snapshots, user
(whoami, WireGuard config, API key) and admin (users, Guacamole). Endpoints that return 404 on a server
show "not available" instead of failing.

## How it is served

The server embeds `lanista-api/webUI/` when built with the `embedwebui` Go build tag
(`lanista-api/embedded_webui.go`) and serves it at `/ui/` with an `index.html` fallback; `/` redirects
to `/ui`. That's why Vite's `base` is `/ui/`. Navigation inside the app uses the URL hash
(`/ui/#/templates`), so it does not depend on the fallback.

Sign in with the server URL (empty = same origin, the normal case when the UI is embedded) and your
API key (`lanista user apikey`). Both are stored in the browser's `localStorage`; the key is sent as
the `X-API-KEY` header, like the CLI does. To use a different server origin than the one serving the
UI, that server must allow the browser's cross-origin requests; the same-origin setup needs nothing.

## Develop

```sh
cd webui
npm ci
LANISTA_URL=https://<lanista-server>:8080 npm run dev   # http://localhost:5173/ui/
```

The dev server proxies `/api` and `/guacamole` to `LANISTA_URL` (default `https://127.0.0.1:8080`, self-signed
certificates accepted), so leave "Server URL" empty when signing in. For a server only reachable
over SSH: `ssh -L 8080:127.0.0.1:8080 root@<server>` and use the default.

## Build

```sh
make webui                          # npm ci + build, copies webui/dist to lanista-api/webUI (gitignored)
make build-server TAGS=embedwebui   # server binary with the UI embedded at /ui
cd lanista-api && go test -tags embedwebui -run TestEmbeddedWebUI .   # check the embed + SPA serving
```

Release builds do the same (`.github/workflows/release.yml`).

## Test

```sh
make test-webui        # npm ci, vitest (src/**/*.test.ts), tsc --noEmit
npm test               # just the unit tests
npm run typecheck
```

The API client (`src/api/client.ts`) is the only module that talks to the server; its tests mock
`fetch`. Not covered yet (see PLAN.md Phase 7): component tests, Playwright E2E against a lab
server, and a contract test against `/api/v2/openapi`.
