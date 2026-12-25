FROM rhasspy/wyoming-piper@sha256:c20e2b4db66e4deafab706bc9200243f6848e87d42e17aa9c7c22b7f8b9d7020 AS onnx
FROM rust:trixie AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
ARG RUN_TESTS=false
# Builds take turns: a second one would replace this one's binary before the copy.
# Rebuild the local crate even when copied sources predate cached artifacts.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=piper-target,sharing=locked,target=/build/target \
    set -eu; \
    cargo clean --release --locked -p wyoming-piper; \
    cargo build --release --locked; \
    if [ "$RUN_TESTS" = true ]; then cargo test --release --frozen; fi; \
    cp target/release/wyoming-piper /server

FROM debian:trixie-slim AS libs
RUN apt-get update && apt-get install -y --no-install-recommends libespeak-ng1 libstdc++6 && rm -rf /var/lib/apt/lists/*
COPY --from=onnx /usr/src/.venv/lib/python3.13/site-packages/onnxruntime/capi/libonnxruntime.so.1.32.0 /libonnxruntime.so
COPY --from=builder /server /server
# Only English text and the mounted Lessac Medium model are supported.
RUN set -eu; mkdir /runtime; \
    cp /server /libonnxruntime.so /runtime/; \
    espeak=$(echo /usr/lib/*/libespeak-ng.so.1); \
    data=$(dirname "$espeak")/espeak-ng-data; \
    cp -L --parents -t /runtime "$espeak" "$data"/phondata "$data"/phonindex \
        "$data"/phontab "$data"/intonations "$data"/en_dict "$data"/lang/gmw/en*; \
    ldd /server /libonnxruntime.so "$espeak" | awk '$2 == "=>" && $3 ~ /^\// {print $3} $1 ~ /^\// && NF == 2 {print $1}' | \
        sort -u | xargs cp -L --parents -t /runtime; \
    cp --parents /etc/ld.so.cache /runtime

FROM scratch
COPY --from=libs /runtime/ /
USER 65532:65532
EXPOSE 10200
HEALTHCHECK --interval=30s --timeout=8s --start-interval=2s CMD ["/server","--health"]
ENTRYPOINT ["/server"]
