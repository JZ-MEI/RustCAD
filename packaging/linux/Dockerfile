# 可复现的 RustCAD Linux 构建环境
# 用法：docker build -f packaging/linux/Dockerfile -t rustcad-linux-build .
#       docker run --rm -v "$PWD":/src -w /src rustcad-linux-build
FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential pkg-config ca-certificates curl \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libx11-dev libxi-dev libxcursor-dev libxrandr-dev libxext-dev \
    libgl1-mesa-dev libegl1-mesa-dev libvulkan-dev libfontconfig1-dev \
    dpkg-dev file fuse \
    && rm -rf /var/lib/apt/lists/*

RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
ENV PATH="/root/.cargo/bin:${PATH}"

WORKDIR /src
CMD ["bash", "packaging/linux/build.sh"]
