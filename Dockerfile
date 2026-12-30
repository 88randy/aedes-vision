# The server and its interface. The phone app is built by .github/workflows/release.yml.

FROM rust:1.100.1-slim-trixie AS server
WORKDIR /src
COPY . .
RUN --mount=type=cache,id=registry-server,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --release --locked --package aedes-server && cp target/release/aedes-server /aedes-server

FROM rust:1.100.1-slim-trixie AS web
COPY --from=oven/bun:1.4.5-slim /usr/local/bin/bun /usr/local/bin/bun
ADD --checksum=sha256:755255661b7742c87dcf7f966d71c5b0b36cc45ab937305f3a5d297c46f5e797 \
    https://github.com/trunk-rs/trunk/releases/download/v0.22.3/trunk-x86_64-unknown-linux-gnu.tar.gz /tmp/trunk.tgz
RUN tar xzf /tmp/trunk.tgz -C /usr/local/bin trunk && rustup target add wasm32-unknown-unknown
RUN mkdir /files
WORKDIR /src
COPY . .
RUN bun install --frozen-lockfile
RUN --mount=type=cache,id=registry-web,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cd crates/ui && trunk build --release --locked

# Takes the streets of an area from a file with the whole world.
FROM protomaps/go-pmtiles:v1.31.2@sha256:06574f01f55a78f78f887bc7ebf729a5c093c0d6e17d9876300cfcb0758b59d3 AS pmtiles

# Without a shell or a package manager.
FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=server /aedes-server /aedes-server
COPY --from=web /src/dist /web
COPY --from=web --chown=nonroot:nonroot /files /files
COPY --from=pmtiles /go-pmtiles /go-pmtiles
ENV WEB_DIR=/web FILES_DIR=/files FIREBASE_DIR=/firebase MAP_TOOL=/go-pmtiles LISTEN=0.0.0.0:8080 BEHIND_PROXY=true
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=6s --start-period=20s --start-interval=1s CMD ["/aedes-server", "health"]
ENTRYPOINT ["/aedes-server"]
CMD ["serve"]
