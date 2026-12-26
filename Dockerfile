# The backend, the agents and the search in one program. The website is on Vercel.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked -p app

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 tekmerion \
    && install -d -o tekmerion /data
COPY --from=build /src/target/release/app /usr/local/bin/tekmerion
# Everything worth keeping is in /data, so that is where the host puts its disk.
ENV TEKMERION_ADDR=0.0.0.0:4000 \
    TEKMERION_DB=/data/tekmerion.db \
    TEKMERION_BACKUPS=/data/backups \
    TEKMERION_HTTPS=1
WORKDIR /data
USER tekmerion
EXPOSE 4000
CMD ["tekmerion"]
