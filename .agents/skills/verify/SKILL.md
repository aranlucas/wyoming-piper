---
name: verify
description: Verify the wyoming-piper server by building its Docker image, running it with the real voice model, and speaking the Wyoming protocol to it over TCP. Use after changing the protocol, synthesis, the worker, dependencies or the Dockerfile. Skip for docs-only changes.
---

# Verify wyoming-piper

`docker buildx build --build-arg RUN_TESTS=true .` runs the unit tests. This skill runs the image Home Assistant runs and listens to what it says.

## Launch

Needs Docker on arm64, Python 3 and `curl`. No secrets. Run everything in one zsh or bash shell, from the repo root. The first build takes several minutes. The voice model is a public 61 MB download, checked against its hash.

Docker picks a free loopback port, and every container and image name is private to this run, so two runs can share a machine. After Docker's address is read, the run uses an empty home and Docker config folder, so it does not read a registry login.

```sh
valid_run() {
  [ -n "${RUN:-}" ] && [ -n "${EVIDENCE:-}" ] && [ -n "${OWNER:-}" ] &&
    [ "$(cd "$RUN" && pwd -P)" = "$RUN" ] && [ "$(cd "$EVIDENCE" && pwd -P)" = "$EVIDENCE" ] &&
    [ -f "$RUN/.verify-run" ] && [ ! -L "$RUN/.verify-run" ] && printf '%s\n' "piper" "$RUN" "$EVIDENCE" "$OWNER" | cmp -s - "$RUN/.verify-run"
}
prepare() {
  RUN= EVIDENCE= OWNER= READY=
  RUN=$(mktemp -d "${TMPDIR:-/tmp}/verify.XXXXXXXXXX") && [ -n "$RUN" ] && RUN=$(cd "$RUN" && pwd -P) &&
    EVIDENCE=${VERIFY_EVIDENCE:-$(mktemp -d "${TMPDIR:-/tmp}/verify.XXXXXXXXXX")} && [ -n "$EVIDENCE" ] && mkdir -p "$EVIDENCE" && EVIDENCE=$(cd "$EVIDENCE" && pwd -P) || return 1
  case "$EVIDENCE/" in "$RUN/"*) return 1;; esac
  OWNER=${RUN##*/}-$$
  printf '%s\n' "piper" "$RUN" "$EVIDENCE" "$OWNER" > "$RUN/.verify-run" && valid_run || return 1
  printf 'RUN=%q EVIDENCE=%q OWNER=%q\n' "$RUN" "$EVIDENCE" "$OWNER"
}
REAL_HOME=$HOME
sources() { (git ls-files -co --exclude-standard src; echo Cargo.toml; echo Cargo.lock; echo Dockerfile; echo .dockerignore) | sort | while read -r f; do shasum -a 256 "$f"; done | shasum -a 256 | cut -d' ' -f1; }
cid() { cat "$RUN/$1.cid"; }
private_docker() {
  HOST=$(docker context inspect -f '{{.Endpoints.docker.Host}}') && [ -n "$HOST" ] &&
    PLUGIN=$(docker info -f '{{range .ClientInfo.Plugins}}{{if eq .Name "buildx"}}{{.Path}}{{end}}{{end}}') && [ -n "$PLUGIN" ] || return 1
  echo "{\"cliPluginsExtraDirs\":[\"$(dirname "$PLUGIN")\"]}" > "$RUN/docker/config.json"
  export DOCKER_HOST=$HOST DOCKER_CONFIG=$RUN/docker HOME=$RUN/home
}
model() {
  for f in en_US-lessac-medium.onnx.json en_US-lessac-medium.onnx; do
    curl -fsSL -o "$RUN/data/$f" "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/lessac/medium/$f" || return 1
  done
  (cd "$RUN/data" && shasum -a 256 -c) <<'SUMS'
efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0  en_US-lessac-medium.onnx.json
5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f  en_US-lessac-medium.onnx
SUMS
}
serve() {
  docker run -d --label "verify.run=$RUN" --cidfile "$RUN/$1.cid" -p 127.0.0.1::10200 -e PIPER_IDLE_SECONDS=10 -v "$RUN/data:/data:ro" "$TAG" > /dev/null || return 1
  for i in $(seq 60); do docker exec "$(cid "$1")" /server --health 2> /dev/null && return 0; sleep 0.5; done
  docker logs "$(cid "$1")"; return 1
}
launch() {
  prepare && mkdir "$RUN/data" "$RUN/docker" "$RUN/home" || return 1
  TAG=wyoming-piper:verify-${RUN##*.}
  private_docker && model && SOURCES=$(sources) &&
    docker buildx build --label "verify.run=$RUN" --platform linux/arm64 --label "verify.sources=$SOURCES" --load -t "$TAG" . > "$EVIDENCE/build.log" 2>&1 || { tail -20 "$EVIDENCE/build.log"; return 1; }
  serve main
}
```

## Doctor

It returns 1 unless our container runs the image built from the sources as they are now, and answers.

```sh
doctor() {
  READY=
  valid_run && state=$(docker inspect -f '{{.State.Running}} {{.RestartCount}} {{index .Config.Labels "verify.run"}}' "$(cid main)") && [ "$state" = "true 0 $RUN" ] || { echo "FAIL: not running"; return 1; }
  built=$(docker inspect -f '{{index .Config.Labels "verify.sources"}}' "$(cid main)") && [ -n "$built" ] && [ "$built" = "$(sources)" ] || { echo "FAIL: sources changed since the build"; return 1; }
  docker exec "$(cid main)" /server --health || { echo "FAIL: no answer"; return 1; }
  READY=yes; echo "doctor ok"
}
launch && doctor
```

Go on only after `doctor ok`. `speak` refuses to run until then, and again after a failed `doctor`.

## Drive

Run the helpers in [features/README.md](features/README.md), then the file your change touches, or both.

## Clean up

Works after a crash too: containers are found by the label of this run. In a new shell, first paste the `RUN=… EVIDENCE=… OWNER=…` line that Launch printed. `$EVIDENCE` stays.

```sh
valid_run() {
  [ -n "${RUN:-}" ] && [ -n "${EVIDENCE:-}" ] && [ -n "${OWNER:-}" ] &&
    [ "$(cd "$RUN" && pwd -P)" = "$RUN" ] && [ "$(cd "$EVIDENCE" && pwd -P)" = "$EVIDENCE" ] &&
    [ -f "$RUN/.verify-run" ] && [ ! -L "$RUN/.verify-run" ] && printf '%s\n' "piper" "$RUN" "$EVIDENCE" "$OWNER" | cmp -s - "$RUN/.verify-run"
}
TAG=wyoming-piper:verify-${RUN##*.}
inventory() {
  local rows id owner
  rows=$(docker ps -a --no-trunc --filter "label=verify.run=$RUN" --format 'table {{.ID}}') || return 1
  [ "${rows%%$'\n'*}" = 'CONTAINER ID' ] || return 1
  IDS=()
  while IFS= read -r id; do
    [ "$id" != 'CONTAINER ID' ] || continue
    [[ "$id" =~ ^[0-9a-f]{64}$ ]] && owner=$(docker inspect -f '{{index .Config.Labels "verify.run"}}' "$id") && [ "$owner" = "$RUN" ] || return 1
    IDS+=("$id")
  done <<< "$rows"
  [ "$TAG" = "wyoming-piper:verify-${RUN##*.}" ] && rows=$(docker images --no-trunc --format 'table {{.ID}}' "$TAG") || return 1
  [ "${rows%%$'\n'*}" = 'IMAGE ID' ] || return 1
  IMAGE=
  if [ "$rows" != 'IMAGE ID' ]; then
    IMAGE=${rows#*$'\n'}
    [[ "$IMAGE" =~ ^sha256:[0-9a-f]{64}$ ]] || return 1
    owner=$(docker image inspect -f '{{.Id}} {{index .Config.Labels "verify.run"}}' "$TAG") && [ "$owner" = "$IMAGE $RUN" ] || return 1
  fi
}
clean() {
  local id; READY=
  valid_run && inventory || return 1
  for id in main stop none half; do
    [ ! -s "$RUN/$id.cid" ] || { id=$(cat "$RUN/$id.cid") && [[ " ${IDS[*]} " = *" $id "* ]]; } || return 1
  done
  if [ -s "$RUN/main.cid" ]; then
    id=$(cat "$RUN/main.cid") && [[ " ${IDS[*]} " = *" $id "* ]] && docker logs "$id" > "$EVIDENCE/server.log" 2>&1 || return 1
  fi
  for id in "${IDS[@]}"; do docker rm -f -v "$id" || return 1; done
  [ -z "$IMAGE" ] || docker image rm "$TAG" || return 1
  inventory && [ "${#IDS[@]}" = 0 ] && [ -z "$IMAGE" ] && valid_run && rm -rf "${RUN:?}" || return 1
  RUN=
  unset DOCKER_HOST DOCKER_CONFIG; HOME=${REAL_HOME:-$HOME}
  ls -d "$EVIDENCE"
}
clean
```

Expect the evidence folder last. The build cache stays, for the next build.

## Report

Give the output of each step, how long the audio was, and whether a person listened to it. Say that Home Assistant itself was not tested.
