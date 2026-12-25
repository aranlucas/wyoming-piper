# Start, idle and stop

The server starts without loading the voice. The first request starts a worker process, and the server ends it after the idle time to give the memory back.

## Sub-features

- The idle worker is unloaded, and the next request starts a new one
- `docker stop` ends the server at once
- A missing model file ends the start with a clear error

## How to get to it (user POV)

Start the container, leave it alone, and stop or update it with Docker Compose.

## Driving it with docker

Preconditions: `doctor ok`. The skill sets the idle time to 10 seconds.

1. Speak, then look at the processes. There is a `/server --worker`.

```sh
speak before '{"type":"synthesize","data":{"text":"Still here."}}'; docker top "$(cid main)" | grep -c -- --worker
```

2. Wait for the log to say `Unloaded`. The worker is gone (`0`), and the next request still speaks.

```sh
SEEN=$(docker logs "$(cid main)" 2>&1 | grep -c Unloaded)
for i in $(seq 80); do [ "$(docker logs "$(cid main)" 2>&1 | grep -c Unloaded)" -gt "$SEEN" ] && break; sleep 0.25; done
docker top "$(cid main)" | grep -c -- --worker; speak after '{"type":"synthesize","data":{"text":"Awake again."}}'
```

3. Stop a second server while its worker is loaded. It ends well before the 10 second limit, with `exit 0`.

```sh
ready && serve stop && docker exec "$(cid stop)" /server --health
ready && P=$(docker port "$(cid stop)" 10200/tcp | cut -d: -f2) && python3 "$RUN/say.py" "$P" "$EVIDENCE/stop.wav" '{"type":"synthesize","data":{"text":"Bye."}}'
ready && T=$(date +%s) && docker stop -t 10 "$(cid stop)" > /dev/null && echo "took $(($(date +%s) - T)) s"; docker inspect -f 'exit {{.State.ExitCode}}' "$(cid stop)"
```

4. Break it: start without a model, then with a model but no config. Each ends with `exit 1` and names the missing file.

```sh
ready && { docker run --label "verify.run=$RUN" --cidfile "$RUN/none.cid" "$TAG"; echo "exit $?"; }
ready && { docker run --label "verify.run=$RUN" --cidfile "$RUN/half.cid" -v "$RUN/data/en_US-lessac-medium.onnx:/data/en_US-lessac-medium.onnx:ro" "$TAG"; echo "exit $?"; }
```

## Gotchas

- Compose sends the same signal as `docker stop`. Exit 137 means that the server ignored it and was killed.
- The health check only asks for the voice's name. It does not load the voice, so it can pass while speech fails.
