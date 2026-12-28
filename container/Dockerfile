# DEAS as a server (docs/SERVER.md). Build from the repository root:
#   docker build -f container/Dockerfile -t deas-server .
# ComfyUI, PyTorch and models are not in the image: DEAS installs them onto the volume.

# node:22-trixie-slim
FROM docker.io/library/node@sha256:45721e27b64d8e502e2f73c1662ecc4ec1e21da6c750402cbff7b508b4e42298 AS interface
WORKDIR /deas
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY tsconfig.json vite.config.ts index.html ./
COPY public public
COPY src src
# Types are checked in development; the tests they need are not copied.
RUN npx vite build --mode server

# rust:1.97-trixie
FROM docker.io/library/rust@sha256:4277ce860337f6cfa1b679891bbf689a447f4b3f4f55701742614ad31321cee7 AS program
RUN apt-get update && apt-get install -y --no-install-recommends libdbus-1-dev pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /deas
# Guides and family data are compiled in.
COPY docs docs
COPY src src
COPY theme-packs theme-packs
COPY src-tauri src-tauri
RUN cargo build --manifest-path src-tauri/Cargo.toml --target-dir /build --locked --release \
    --no-default-features --features server --bin deas-server

# debian:trixie-slim
FROM docker.io/library/debian@sha256:110eb7328fd5fe79e6ffe98b9049db1d444f645f6978f5b3575aefdf998d4dea
# git and ffmpeg: DEAS uses them. libgl1 and libglib2.0-0: OpenCV in the node packs.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl ffmpeg git libdbus-1-3 libgl1 libglib2.0-0 tini \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --user-group --no-create-home --home-dir /data/home --shell /usr/sbin/nologin deas \
    && install -d -o deas -g deas -m 700 /data
COPY --from=program /build/release/deas-server /opt/deas/deas-server
COPY --from=interface /deas/dist-web /opt/deas/web
COPY LICENSE licenses /opt/deas/licenses/
COPY --chmod=755 container/start.sh /usr/local/bin/deas-start
EXPOSE 8791
VOLUME /data
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s CMD ["deas-start", "health"]
# tini ends processes ComfyUI may leave behind. The script starts as root only to hand the
# volume to the user `deas`; the server and ComfyUI never run as root.
ENTRYPOINT ["tini", "--", "deas-start"]
