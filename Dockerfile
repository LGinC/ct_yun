FROM rust:1.94-alpine3.23 AS build
RUN apk add --no-cache musl-dev
ARG TARGETPLATFORM
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
# 切换到时间戳较旧的源码时，让 Cargo 重新编译本包并复用第三方依赖。
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,id=ct-yun-musl-${TARGETPLATFORM},target=/build/target,sharing=locked \
    touch src/lib.rs src/main.rs && \
    cargo build --release --locked && \
    cp target/release/ct-yun /ct-yun

FROM alpine:3.23
WORKDIR /app
COPY --from=build /ct-yun /usr/local/bin/ct-yun
USER 1000:1000
STOPSIGNAL SIGTERM
ENTRYPOINT ["ct-yun"]
CMD ["run"]
