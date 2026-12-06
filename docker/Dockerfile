FROM rust:1.100.1-slim
RUN apt-get update && apt-get install -y --no-install-recommends git \
       gcc g++ clang libfontconfig-dev libwayland-dev libwebkit2gtk-4.1-dev libxkbcommon-x11-dev \
       libx11-xcb-dev libssl-dev libzstd-dev libvulkan1 \
    && rm -rf /var/lib/apt/lists/* && rustup component add rustfmt clippy
ENV CARGO_TARGET_DIR=/target INSTA_UPDATE=no CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4
WORKDIR /src
CMD ["sh", "-c", "cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace"]
