# syntax=docker/dockerfile:1
#
# The Herald hub: one web app for several displays. See docs/hub.md.
#
#   docker build -t herald-hub .
#   docker run --init --network host -v herald-hub:/data herald-hub
#
# Builds on the build machine's own architecture and cross-compiles for the
# target, so a multi-platform build (linux/amd64,linux/arm64) needs no
# emulation. Only the Rust workspace is copied in: the firmware, docs and
# target/ stay out of the build.

FROM --platform=$BUILDPLATFORM rust:1-bookworm AS build
ARG BUILDARCH
ARG TARGETARCH
WORKDIR /src

# A C linker and C library for the target when it differs from the build
# machine; the image's own gcc links for its own architecture. The hub
# itself has no C code.
RUN case "$TARGETARCH" in \
      amd64) triple=x86_64-unknown-linux-gnu; gcc=gcc-x86-64-linux-gnu ;; \
      arm64) triple=aarch64-unknown-linux-gnu; gcc=gcc-aarch64-linux-gnu ;; \
      *) echo "no build for $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && if [ "$TARGETARCH" != "$BUILDARCH" ]; then \
      apt-get update \
      && apt-get install -y --no-install-recommends "$gcc" "libc6-dev-$TARGETARCH-cross" \
      && rm -rf /var/lib/apt/lists/*; \
    fi \
    && rustup target add "$triple" \
    && echo "$triple" > /triple
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc

COPY Cargo.toml Cargo.lock ./
COPY crates crates
# The version the hub reports. The build has no git to ask, so without it
# the hub says it is a development build (0.2.0-dev); CI passes the release
# version, or the commit for the nightly image.
ARG HERALD_VERSION=
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,sharing=locked \
    triple="$(cat /triple)" \
    && cargo build --release --locked -p hub --target "$triple" \
    && mkdir -p /out/data \
    && cp "target/$triple/release/herald-hub" /out/

# glibc and nothing else; runs as the user "nonroot" (65532).
FROM gcr.io/distroless/cc-debian12:nonroot
LABEL org.opencontainers.image.title="Herald hub" \
      org.opencontainers.image.description="One web app for several Herald displays" \
      org.opencontainers.image.licenses="MIT"
COPY --from=build /out/herald-hub /herald-hub
# A fresh volume takes this directory's owner, so the hub can write to it.
COPY --from=build --chown=65532:65532 /out/data /data
ENV HERALD_HUB_LISTEN=0.0.0.0:8090 \
    HERALD_HUB_DATA=/data
VOLUME /data
EXPOSE 8090
ENTRYPOINT ["/herald-hub"]
