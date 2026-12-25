# wyoming-piper

Rust Wyoming TTS server for local Piper speech (`en_US-lessac-medium`), used as the fallback/alternate voice in Home Assistant.

## Runtime

- Port: `10200`
- Mount: `/data` — read-only external volume `wyoming-piper-data` with `en_US-lessac-medium.onnx` and `en_US-lessac-medium.onnx.json`
- Environment: `PIPER_IDLE_SECONDS` (default 3600): how long the voice stays in memory after the last request
- Image: `ghcr.io/aranlucas/wyoming-piper:v1.0.0`

## Build

```sh
docker buildx build --platform linux/arm64 \
  -t ghcr.io/aranlucas/wyoming-piper:v1.0.0 --push .
```

Docker Compose configuration lives in the `aranlucas/homelab` repo (`hosts/mac-mini/homeassistant/compose.yaml`).
