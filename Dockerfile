# syntax=docker/dockerfile:1
FROM --platform=$BUILDPLATFORM rust:1.100-slim-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake crossbuild-essential-amd64
RUN rustup target add x86_64-unknown-linux-gnu
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc \
    CXX_x86_64_unknown_linux_gnu=x86_64-linux-gnu-g++ \
    SQLX_OFFLINE=true
WORKDIR /hub
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/hub/target \
    cargo build --release --locked --target x86_64-unknown-linux-gnu \
    && cp target/x86_64-unknown-linux-gnu/release/hub /usr/local/bin/hub

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /usr/local/bin/hub /hub
EXPOSE 9999
ENTRYPOINT ["/hub"]
