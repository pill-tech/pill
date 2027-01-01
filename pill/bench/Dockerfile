# syntax=docker/dockerfile:1
# PillBench's public runner image: pill-hub, pill-node and pill-gateway built
# from this checkout, the pinned harnesses, Node 22 and pill/bench/, so anyone
# can run PillBench the same way. Build from the repository root:
#
#   docker build -f pill/bench/Dockerfile -t pillbench .
#     [--build-arg CARGO_PROFILE=dev]   a quicker, unoptimised build (default release)
#                                       (its pill-node, unstripped, is past the hub's 256 MiB for a sandbox
#                                       and this image has no strip: WayBench then reports a setup gap for
#                                       its read-only Contact; the release build is stripped already)
#     [--build-arg CARGO_JOBS=4]        cargo's jobs (default 2: a release build per job needs ~3 GiB)
#   docker run --rm -e ANTHROPIC_API_KEY -v "$PWD/out:/out" pillbench \
#     node pill/bench/hive/cli.mjs --hub /usr/local/bin/pill-hub --node /usr/local/bin/pill-node \
#       --byo --harness claude-code=claude-opus-5-5 --scale quick --out /out/hive
#   docker run --rm --env-file waybench.env -v "$PWD/out:/out" pillbench \
#     node pill/e2e/way-bench.mjs --hub /usr/local/bin/pill-hub --node /usr/local/bin/pill-node \
#       --byo --harness claude-code=claude-opus-5-5 --scale quick --out /out/way
#   docker run --rm -e ANTHROPIC_API_KEY -v "$PWD/out:/out" pillbench \
#     node pill/e2e/wiki-bench.mjs --hub /usr/local/bin/pill-hub --node /usr/local/bin/pill-node \
#       --byo --harness claude-code=claude-opus-5-5 --scale quick --out /out/wiki
#   docker run --rm -e ANTHROPIC_API_KEY -v "$PWD/out:/out" pillbench \
#     node pill/e2e/check-in-bench.mjs --hub /usr/local/bin/pill-hub --node /usr/local/bin/pill-node \
#       --byo --harness claude-code=claude-opus-5-5 --scale quick --out /out/check-in
#   docker run --rm -e ANTHROPIC_API_KEY -v "$PWD/out:/out" pillbench \
#     node pill/e2e/ask-bench.mjs --hub /usr/local/bin/pill-hub --node /usr/local/bin/pill-node \
#       --byo --harness claude-code=claude-opus-5-5 --scale quick --out /out/ask
#
# waybench.env holds your model key and the fact extractor's settings
# (PILL_BENCH_EXTRACTOR*, pill/bench/way/extractor/adapters.mjs): Tracks B and
# C stop before any world boots without them; `--only A1,A2,A3` needs none.
# Private held-out variants (*.private.mjs, wherever kept) never enter
# the image (Dockerfile.dockerignore); mount yours over
# /opt/pill/pill/bench/way/heldout (read-only) and they load as in a checkout.
#
# The mounted /out keeps the report. Nothing in the image holds a key:
# pass yours at run time (PILL_BENCH_API_KEY, ANTHROPIC_API_KEY or
# OPENAI_API_KEY), or point --router at a pill-router.

# ---------------------------------------------------------------- build
FROM rust:1-bookworm AS build
RUN apt-get update \
 && apt-get install -y --no-install-recommends clang lld pkg-config libssl-dev cmake protobuf-compiler \
 && rm -rf /var/lib/apt/lists/*
# rust-toolchain.toml pins the Rust release CI builds with; rustup installs it on first use.
# Dockerfile.dockerignore (beside this file) keeps target/ and node_modules/ out of the context.
COPY . /src
# Cargo runs from pill/ and pill/crates/node as CI does, so pill/.cargo/config.toml
# (its SQLite flags and linker) applies.
WORKDIR /src/pill
ARG CARGO_PROFILE=release
ARG CARGO_JOBS=2
# Cargo's jobs held to what an 8 GB machine takes (boat-rust-env.sh keeps a CARGO_BUILD_JOBS
# already set). The registry and both target folders are BuildKit caches, so a rebuild is
# incremental; the binaries are copied out of them in the same step.
ENV CARGO_BUILD_JOBS=${CARGO_JOBS}
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/pill/target \
    --mount=type=cache,target=/src/pill/crates/node/target \
    . scripts/boat-rust-env.sh \
 && cargo build --locked --profile "$CARGO_PROFILE" -p pill-hub -p pill-gateway \
 && (cd crates/node && cargo build --locked --profile "$CARGO_PROFILE") \
 && out=$([ "$CARGO_PROFILE" = dev ] && echo debug || echo "$CARGO_PROFILE") \
 && mkdir -p /out/bin \
 && cp "crates/node/target/$out/pill-node" "target/$out/pill-hub" "target/$out/pill-gateway" /out/bin/

# --------------------------------------------------------------- harnesses
FROM node:22-bookworm-slim AS harnesses
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl tar unzip python3 python3-venv jq \
 && rm -rf /var/lib/apt/lists/*
COPY pill/packaging/harness-pins.json /src/pill/packaging/harness-pins.json
COPY pill/scripts/harness-smoke-install.sh /src/pill/scripts/harness-smoke-install.sh
# The exact, digest-checked versions Pill's own smoke gate drives (the manifest lands in /opt/harnesses/manifest.json).
# The script is not executable in Git (CI runs it through bash too).
RUN bash /src/pill/scripts/harness-smoke-install.sh --mode pinned --prefix /opt/harnesses --harnesses claude-code,codex,pi

# ------------------------------------------------------------------ runner
FROM node:22-bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates git openssl procps \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --shell /bin/bash bench
COPY --from=build /out/bin/ /usr/local/bin/
COPY --from=harnesses /opt/harnesses /opt/harnesses
WORKDIR /opt/pill
COPY pill/bench pill/bench
COPY pill/e2e/lib pill/e2e/lib
# The Contact's own sandbox (pill/bench/kit/sandbox.mjs): the mock provider and its test certificate.
COPY pill/e2e/sandbox-provider-suite/lib/testtls.mjs pill/e2e/sandbox-provider-suite/lib/testtls.mjs
COPY pill/e2e/sandbox-provider-suite/mock/pill-sandbox-mock.mjs pill/e2e/sandbox-provider-suite/mock/pill-sandbox-mock.mjs
COPY pill/e2e/hive-bench pill/e2e/hive-bench
COPY pill/e2e/hive-bench.mjs pill/e2e/hive-bench.mjs
COPY pill/e2e/way-bench.mjs pill/e2e/way-bench.mjs
COPY pill/e2e/wiki-bench.mjs pill/e2e/wiki-bench.mjs
COPY pill/e2e/check-in-bench.mjs pill/e2e/check-in-bench.mjs
COPY pill/e2e/ask-bench.mjs pill/e2e/ask-bench.mjs
COPY pill/e2e/package.json pill/e2e/package.json
ENV PATH="/opt/harnesses/bin:${PATH}"
# Readable by the bench user whatever umask the build context was checked out with
# (a 0077 checkout gives every copied file mode 600, owned by root).
RUN chmod -R a+rX /opt/pill \
 && mkdir -p /out && chown bench:bench /out
USER bench
CMD ["sh", "-c", "node pill/bench/hive/cli.mjs --list && node pill/e2e/way-bench.mjs --list"]
