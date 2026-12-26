# Where the AppImage is made: a program built here runs on this Linux and on the newer ones.
FROM ubuntu:22.04
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl gcc g++ libfontconfig-dev libxkbcommon-x11-dev pkg-config squashfs-tools \
    && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/rustup CARGO_HOME=/cargo CARGO_TARGET_DIR=/target PATH=/cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin
ARG RUSTUP=1.29.4
ARG RUSTUP_SHA256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
RUN curl -fsSLo /tmp/rustup-init \
        "https://static.rust-lang.org/rustup/archive/$RUSTUP/x86_64-unknown-linux-gnu/rustup-init" \
    && echo "$RUSTUP_SHA256  /tmp/rustup-init" | sha256sum --check \
    && chmod +x /tmp/rustup-init \
    && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain none \
    && rm /tmp/rustup-init
WORKDIR /src
# The app looks first at the libraries that come with it. What is made belongs to the owner of the sources.
CMD FLUXIO_RELEASE=1 cargo rustc --release --locked -p fluxio-app --bin fluxio -- \
        -C 'link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib' \
    && scripts/make-appimage.sh /target/release/fluxio target/dist target/licenses.txt \
    && chown -R --reference=Makefile target/dist target/appimage-runtime-*
