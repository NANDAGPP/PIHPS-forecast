# syntax=docker/dockerfile:1

FROM rust:1.100-bookworm AS build
WORKDIR /app
COPY . .
# The cache mounts keep compiled dependencies between builds, so that only changed crates
# are compiled again.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked -p pihps-cli \
    && cp target/release/pihps /usr/local/bin/pihps

FROM debian:bookworm-slim
RUN useradd --uid 1000 --create-home pihps
WORKDIR /app
COPY --from=build /usr/local/bin/pihps /usr/local/bin/pihps
COPY configs configs
USER pihps
EXPOSE 8080
ENTRYPOINT ["pihps"]
CMD ["serve", "--address", "0.0.0.0:8080"]
