# Speech over the Wyoming protocol

Home Assistant connects over TCP, sends JSON events and gets audio back. One connection can send whole sentences or stream text in chunks.

## Sub-features

- Describe: the server names its voice
- Whole text, and text in chunks
- Refusals: unknown voice, broken JSON, oversized frames
- Several clients at once

## How to get to it (user POV)

In Home Assistant, a voice assistant uses this server for text-to-speech. The user hears the reply.

## Driving it with say.py

Preconditions: `doctor ok`. `speak <wav name> <events>` prints the replies and saves the audio in `$EVIDENCE`.

1. Describe. `info` names the voice `en_US-lessac-medium`.

```sh
speak describe '{"type":"describe"}'; docker exec "$(cid main)" /server --health; echo "health $?"
```

2. Speak. `audio-start`, `audio-stop`, about 2 s, peak 32767. Play `hello.wav` if you can hear it, or say that nobody listened.

```sh
speak hello '{"type":"synthesize","data":{"text":"Hello from Piper. It works."}}'
```

3. Stream, with a word split across two chunks. `audio-start`, `audio-stop`, `synthesize-stopped`, about 1 s.

```sh
speak stream '{"type":"synthesize-start","data":{}}' '{"type":"synthesize-chunk","data":{"text":"One. Tw"}}' '{"type":"synthesize-chunk","data":{"text":"o."}}' '{"type":"synthesize-stop"}'
```

4. Break it: an unknown voice, broken JSON and a huge frame. Each gets `error {"code": "synthesis_failed", "text": "Piper request failed"}` and 0.0 s.

```sh
speak voice '{"type":"synthesize","data":{"text":"Hi","voice":{"name":"nope"}}}'; speak json '{bad'; speak huge '{"type":"synthesize","data_length":999999999}'
```

5. Break it: empty text gives `audio-start`, `audio-stop` and 0.0 s. Then 600 characters without punctuation give one `audio-start` and more than 15 s.

```sh
speak empty '{"type":"synthesize","data":{"text":""}}'
speak long "{\"type\":\"synthesize\",\"data\":{\"text\":\"$(python3 -c 'print("piper " * 100)')\"}}"
```

6. Five clients at once. Five lines, each about 1 s.

```sh
for i in 1 2 3 4 5; do speak "client$i" "{\"type\":\"synthesize\",\"data\":{\"text\":\"Number $i.\"}}" | tail -1 & done; wait
```

7. The log holds one `Wyoming:` line for each of the three refusals in step 4, so this prints `3`.

```sh
docker logs "$(cid main)" 2>&1 | grep -c '^Wyoming:'
```

## Gotchas

- The error event never says why. The reason is in the log.
- In zsh, a background loop prints job numbers between the results.
