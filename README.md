# wyoming-piper

Rust Wyoming TTS server for local Piper speech (`en_US-lessac-high`), used as the fallback/alternate voice in Home Assistant.

## Runtime

- Port: `10200`
- Mount: `/data` — read-only external volume `wyoming-piper-data` with `en_US-lessac-high.onnx` and `en_US-lessac-high.onnx.json`
- Environment: `PIPER_IDLE_SECONDS` (default 300)
- Image: `ghcr.io/aranlucas/wyoming-piper:v1.0.0`

## Build

```sh
docker buildx build --platform linux/arm64 \
  -t ghcr.io/aranlucas/wyoming-piper:v1.0.0 --push .
```

Docker Compose configuration lives in the `aranlucas/homelab` repo (`hosts/mac-mini/homeassistant/compose.yaml`).
