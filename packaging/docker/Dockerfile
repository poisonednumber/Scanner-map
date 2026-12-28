# docker build -f packaging/docker/Dockerfile -t scanner-map .
FROM node:24-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web .
RUN npm run build

FROM rust:1-slim-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends gcc g++ make cmake pkg-config && rm -rf /var/lib/apt/lists/*
ARG SM_UPDATE_PUBLIC_KEY SM_RADIOREFERENCE_APP_KEY
WORKDIR /src
COPY . .
COPY --from=web /web/dist web/dist
RUN cargo build --release --locked -p scanner-map

FROM debian:bookworm-slim
# libgomp and vulkan are what the speech and AI engines need.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libgomp1 libvulkan1 mesa-vulkan-drivers curl tini \
 && rm -rf /var/lib/apt/lists/* && useradd --uid 1000 --create-home scanner && mkdir /data && chown scanner /data
COPY --from=build /src/target/release/scanner-map /usr/local/bin/
ENV SCANNER_MAP_DATA=/data SCANNER_MAP_DOCKER=1
USER scanner
VOLUME /data
EXPOSE 3000
HEALTHCHECK --interval=30s --start-period=30s CMD curl -fsS http://127.0.0.1:3000/healthz || exit 1
ENTRYPOINT ["tini", "--", "scanner-map", "--no-browser"]
