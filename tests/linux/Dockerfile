FROM docker.io/library/rust:1.100.1-slim-trixie

# Use the image's pinned stable compiler even inside the rust-toolchain.toml tree.
ENV RUSTUP_TOOLCHAIN=1.100.1
RUN rustup component add rustfmt clippy

RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends ca-certificates curl; \
    curl -fsSL https://apt.llvm.org/llvm-snapshot.gpg.key -o /etc/apt/keyrings/llvm.asc; \
    echo '8b2a587ffd672c4687e7581dad4b2f6c1bb2ad6b480cd9771ba2ff48e0b8c75d  /etc/apt/keyrings/llvm.asc' | sha256sum -c -; \
    echo 'deb [signed-by=/etc/apt/keyrings/llvm.asc] https://apt.llvm.org/trixie/ llvm-toolchain-trixie-23 main' > /etc/apt/sources.list.d/llvm.list; \
    apt-get update -o APT::Update::Error-Mode=any; \
    apt-get install -y --no-install-recommends \
        clang-23 libclang-rt-23-dev llvm-23 mlir-23-tools python3 zlib1g-dev \
        mesa-vulkan-drivers libvulkan1 vulkan-tools spirv-tools; \
    rm -rf /var/lib/apt/lists/*; \
    mkdir -m 700 /tmp/xdg; \
    ln -s /usr/share/vulkan/icd.d/lvp_icd*.json /tmp/lavapipe.json; \
    test -f /tmp/lavapipe.json

ENV LLVM_BIN_DIR=/usr/lib/llvm-23/bin \
    VK_DRIVER_FILES=/tmp/lavapipe.json XDG_RUNTIME_DIR=/tmp/xdg \
    VERO_TEST_VULKAN=1 VERO_TEST_VULKAN_F64=1 \
    CARGO_TARGET_DIR=/tmp/target CARGO_PROFILE_DEV_DEBUG=0
WORKDIR /vero
