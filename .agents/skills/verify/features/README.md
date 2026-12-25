# Feature map

| Feature | File |
| --- | --- |
| Speech over the Wyoming protocol | [speech.md](speech.md) |
| Start, idle and stop | [lifecycle.md](lifecycle.md) |

## Baseline preconditions

Run Launch and Doctor from [SKILL.md](../SKILL.md) in the same shell, and see `doctor ok`. The files do not depend on each other.

## Helpers

Run this once, in the same shell. `speak <wav name> <event>...` talks to the main server and saves the audio in `$EVIDENCE`.

```sh
cat > "$RUN/say.py" <<'PY'
# say.py <port> <wav file> <event json>...: send Wyoming events, print the replies, save the audio
import array, json, socket, sys, wave
s = socket.create_connection(("127.0.0.1", int(sys.argv[1])), 60)
s.sendall("".join(event + "\n" for event in sys.argv[3:]).encode())
s.shutdown(socket.SHUT_WR)
replies, pcm = s.makefile("rb"), b""
while line := replies.readline():
    event = json.loads(line)
    pcm += replies.read(event["payload_length"])
    if event["type"] != "audio-chunk":
        print(event["type"], json.dumps(event["data"])[:160])
peak = max(map(abs, array.array("h", pcm)), default=0)
print(f"{len(pcm) / 2 / 22050:.1f} s of audio, peak {peak}")
with wave.open(sys.argv[2], "wb") as w:
    w.setparams((1, 2, 22050, 0, "NONE", ""))
    w.writeframes(pcm)
PY
ready() { [ "$READY" = yes ] || { echo "run doctor first" >&2; return 1; }; }
port() { docker port "$(cid main)" 10200/tcp | cut -d: -f2; }
speak() { ready || return 1; name=$1; shift; python3 "$RUN/say.py" "$(port)" "$EVIDENCE/$name.wav" "$@"; }
```

## Proof rules

- `audio-stop` is not proof of speech. Check the seconds and the peak too: a voice peaks at 32767, silence at 0.
- After a refused request, make one good request. The server must still speak.
- Durations vary by about 0.2 s, because the voice adds noise. Do not compare WAV files byte for byte.
