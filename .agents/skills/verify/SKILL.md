---
name: verify
description: Verify the wyoming-piper server by building its Docker image, running it with the real voice model, and speaking the Wyoming protocol to it over TCP. Use after changing the protocol, synthesis, the worker, dependencies or the Dockerfile. Skip for docs-only changes.
---

# Verify wyoming-piper

`docker buildx build --build-arg RUN_TESTS=true .` runs the unit tests. This skill runs the image Home Assistant runs and listens to what it says.

## Launch

Needs Docker on arm64, Python 3 and `curl`. No secrets. Run everything in one zsh or bash shell, from the repo root. The first build takes several minutes. The voice model is a public 109 MB download, checked against its hash.

Docker picks a free loopback port, and every container and image name is private to this run, so two runs can share a machine. After Docker's address is read, the run uses an empty home and Docker config folder, so it does not read a registry login.

```sh
EVIDENCE=${VERIFY_EVIDENCE:-$(mktemp -d)}; RUN=$(mktemp -d); mkdir "$RUN/data" "$RUN/docker" "$RUN/home"; REAL_HOME=$HOME
TAG=wyoming-piper:verify-$(basename "$RUN")
sources() { (git ls-files -co --exclude-standard src; echo Cargo.toml; echo Cargo.lock; echo Dockerfile; echo .dockerignore) | sort | while read -r f; do shasum -a 256 "$f"; done | shasum -a 256 | cut -d' ' -f1; }
id() { cat "$RUN/$1.cid"; }
private_docker() {
  HOST=$(docker context inspect -f '{{.Endpoints.docker.Host}}') &&
    PLUGIN=$(docker info -f '{{range .ClientInfo.Plugins}}{{if eq .Name "buildx"}}{{.Path}}{{end}}{{end}}') || return 1
  echo "{\"cliPluginsExtraDirs\":[\"$(dirname "$PLUGIN")\"]}" > "$RUN/docker/config.json"
  export DOCKER_HOST=$HOST DOCKER_CONFIG=$RUN/docker HOME=$RUN/home
}
model() {
  for f in en_US-lessac-high.onnx.json en_US-lessac-high.onnx; do
    curl -fsSL -o "$RUN/data/$f" "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/lessac/high/$f" || return 1
  done
  (cd "$RUN/data" && shasum -a 256 -c) <<'SUMS'
db42b97d9859f257bc1561b8ed980e7fb2398402050a74ddd6cbec931a92412f  en_US-lessac-high.onnx.json
4cabf7c3a638017137f34a1516522032d4fe3f38228a843cc9b764ddcbcd9e09  en_US-lessac-high.onnx
SUMS
}
# serve <name>: start a server and wait until it answers. Its ID is saved first, for the clean up.
serve() {
  docker run -d --cidfile "$RUN/$1.cid" -p 127.0.0.1::10200 -e PIPER_IDLE_SECONDS=10 -v "$RUN/data:/data:ro" "$TAG" > /dev/null || return 1
  for i in $(seq 60); do docker exec "$(id "$1")" /server --health 2> /dev/null && return 0; sleep 0.5; done
  docker logs "$(id "$1")"; return 1
}
launch() {
  private_docker && model && SOURCES=$(sources) &&
    docker buildx build --platform linux/arm64 --label "verify.sources=$SOURCES" --load -t "$TAG" . > "$EVIDENCE/build.log" 2>&1 || { tail -20 "$EVIDENCE/build.log"; return 1; }
  serve main
}
```

## Doctor

It returns 1 unless our container runs the image built from the sources as they are now, and answers.

```sh
doctor() {
  READY=
  [ "$(docker inspect -f '{{.State.Running}} {{.RestartCount}}' "$(id main)")" = "true 0" ] || { echo "FAIL: not running"; return 1; }
  [ "$(docker inspect -f '{{index .Config.Labels "verify.sources"}}' "$(id main)")" = "$(sources)" ] || { echo "FAIL: sources changed since the build"; return 1; }
  docker exec "$(id main)" /server --health || { echo "FAIL: no answer"; return 1; }
  READY=yes; echo "doctor ok"
}
launch && doctor
```

Go on only after `doctor ok`. `say` refuses to run until then, and again after a failed `doctor`.

## Drive

Run the helpers in [features/README.md](features/README.md), then the file your change touches, or both.

## Clean up

Works after a crash too: a stopped container is removed by its saved ID. `$EVIDENCE` stays.

```sh
docker logs "$(id main)" > "$EVIDENCE/server.log" 2>&1
for f in $(find "$RUN" -name '*.cid'); do docker rm -f "$(cat "$f")" > /dev/null; done
docker rmi "$TAG" > /dev/null; docker images -q "$TAG"; docker ps -aq --filter "ancestor=$TAG"
unset DOCKER_HOST DOCKER_CONFIG; HOME=$REAL_HOME; rm -rf "${RUN:?}"; ls -d "$EVIDENCE"
```

It prints only the evidence folder. The build cache stays, for the next build.

## Report

Give the output of each step, how long the audio was, and whether a person listened to it. Say that Home Assistant itself was not tested.
