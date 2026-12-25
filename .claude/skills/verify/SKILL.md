---
name: verify
description: Verify the wyoming-piper server by building its Docker image, running it with the real voice model, and speaking the Wyoming protocol to it over TCP. Use after changing the protocol, synthesis, the worker, dependencies or the Dockerfile. Skip for docs-only changes.
---

# Verify wyoming-piper

`docker buildx build --build-arg RUN_TESTS=true .` runs the unit tests. This skill runs the image Home Assistant runs and listens to what it says.

## Launch

Needs Docker on arm64, Python 3 and `curl`. No secrets. It uses port 10201, because a real server may be on 10200. If 10201 is taken, pick another; never stop a container you did not start. Run everything in one shell, from the repo root. The first build takes several minutes. The voice model is a public 61 MB download.

```sh
docker buildx build --platform linux/arm64 --load -t wyoming-piper:verify .
OUT=$(mktemp -d); mkdir "$OUT/data"
for f in en_US-lessac-medium.onnx.json en_US-lessac-medium.onnx; do
  curl -fsSL -o "$OUT/data/$f" "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/lessac/medium/$f"
done
docker run -d --name wyoming-piper-verify -p 127.0.0.1:10201:10200 -e PIPER_IDLE_SECONDS=10 -v "$OUT/data:/data:ro" wyoming-piper:verify
cat > "$OUT/say.py" <<'PY'
# say.py <event json>...: send Wyoming events, print the replies, save the audio to say.wav
import json, pathlib, socket, sys, wave
s = socket.create_connection(("127.0.0.1", 10201), 60)
s.sendall("".join(event + "\n" for event in sys.argv[1:]).encode())
s.shutdown(socket.SHUT_WR)
replies, pcm = s.makefile("rb"), b""
while line := replies.readline():
    event = json.loads(line)
    pcm += replies.read(event["payload_length"])
    if event["type"] != "audio-chunk":
        print(event["type"], json.dumps(event["data"])[:160])
print(f"{len(pcm) / 2 / 22050:.1f} s of audio")
with wave.open(str(pathlib.Path(__file__).with_name("say.wav")), "wb") as w:
    w.setparams((1, 2, 22050, 0, "NONE", ""))
    w.writeframes(pcm)
PY
say() { python3 "$OUT/say.py" "$@"; }
until docker exec wyoming-piper-verify /server --health; do sleep 1; done; echo ready
```

Ready when it prints `ready`.

## Drive

1. Describe. `info` names the voice `en_US-lessac-medium`.
2. Speak. `audio-start`, `audio-stop`, about 2 s of audio. Play `$OUT/say.wav` if you can hear it, or say that nobody listened.
3. Stream, with a word split across two chunks. `audio-start`, `audio-stop`, `synthesize-stopped`, about 1 s.

```sh
say '{"type":"describe"}'
say '{"type":"synthesize","data":{"text":"Hello from Piper. It works."}}'
say '{"type":"synthesize-start","data":{}}' '{"type":"synthesize-chunk","data":{"text":"One. Tw"}}' '{"type":"synthesize-chunk","data":{"text":"o."}}' '{"type":"synthesize-stop"}'
```

Then try to break it:

```sh
say '{"type":"synthesize","data":{"text":"Hi","voice":{"name":"nope"}}}'; say '{bad'; say '{"type":"synthesize","data_length":999999999}'   # 4
say '{"type":"synthesize","data":{"text":""}}'                                                                                          # 5
for i in 1 2 3 4 5; do say "{\"type\":\"synthesize\",\"data\":{\"text\":\"Number $i.\"}}" | tail -1 & done; wait                          # 6
sleep 12; docker top wyoming-piper-verify; say '{"type":"synthesize","data":{"text":"Awake again."}}'                                    # 7
docker run --rm wyoming-piper:verify; echo "exit $?"                                                                                     # 8
docker exec wyoming-piper-verify /server --health; echo "health $?"; docker logs wyoming-piper-verify                                    # 9
```

4. An unknown voice, broken JSON and a huge frame each get `error {"text": "Piper request failed", ...}` and 0.0 s of audio.
5. Empty text gives `audio-start`, `audio-stop` and 0.0 s.
6. Five clients at once all get audio.
7. After 10 idle seconds the log says `Unloaded`, `docker top` shows no `--worker` process, and the next request still speaks.
8. Without a model the server exits 1.
9. After all that, health is still 0 and the log holds one `Wyoming:` line per refused request.

## Clean up

```sh
docker rm -f wyoming-piper-verify; docker rmi wyoming-piper:verify; rm -rf "${OUT:?}"
```

## Report

Give the output of each step, how long the audio was, and whether a person listened to it. Say that Home Assistant itself was not tested.
