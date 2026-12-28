#!/usr/bin/env bash
# RustCAD Linux 打包脚本：生成 tar.gz、.deb（若系统有 dpkg-deb）、AppImage（若 PATH 中有 appimagetool）。
# 用法：bash packaging/linux/build.sh
# 环境变量：
#   SKIP_BUILD=1  跳过 cargo build，直接复用 target/release 产物
#   DEB_ARCH=amd64 手动覆盖 deb 架构（默认由 dpkg --print-architecture 获取）
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

VERSION="$(grep -m1 '^version = ' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
ARCH="${ARCH:-$(uname -m)}"
DEB_ARCH="${DEB_ARCH:-$(dpkg --print-architecture 2>/dev/null || echo amd64)}"
OUT="$ROOT/dist"
STAGE_ROOT="$OUT/linux-stage"
APP_DIR_NAME="RustCAD-${VERSION}-linux-${ARCH}"

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
    echo "==> 构建 Release 二进制（cad-app / cad-mcp）"
    cargo build --release -p cad-app -p cad-mcp
fi

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
APP_BIN="$TARGET_DIR/release/cad-app"
MCP_BIN="$TARGET_DIR/release/cad-mcp"
if [[ ! -x "$APP_BIN" || ! -x "$MCP_BIN" ]]; then
    echo "错误：未找到 $APP_BIN 或 $MCP_BIN，请先执行 cargo build --release -p cad-app -p cad-mcp" >&2
    exit 2
fi

rm -rf "$STAGE_ROOT"
mkdir -p "$STAGE_ROOT/$APP_DIR_NAME"

# ---------- 便携 tar.gz ----------
PORTABLE="$STAGE_ROOT/$APP_DIR_NAME"
cp "$APP_BIN" "$PORTABLE/RustCAD"
cp "$MCP_BIN" "$PORTABLE/cad-mcp"
chmod +x "$PORTABLE/RustCAD" "$PORTABLE/cad-mcp"
cp demo.rcad README.md LICENSE "$PORTABLE/"
cp crates/cad-app/assets/icons/LICENSE-tabler "$PORTABLE/LICENSE-tabler.txt"
cp crates/cad-app/assets/icons/LICENSE-lucide "$PORTABLE/LICENSE-lucide.txt"
cp packaging/linux/rustcad.png "$PORTABLE/rustcad.png"
sed 's|^Exec=.*|Exec=RustCAD %F|' packaging/linux/rustcad.desktop > "$PORTABLE/rustcad.desktop"

TARBALL="$OUT/RustCAD-${VERSION}-linux-${ARCH}.tar.gz"
tar -C "$STAGE_ROOT" -czf "$TARBALL" "$APP_DIR_NAME"
echo "生成便携包：$TARBALL"

# ---------- .deb ----------
if command -v dpkg-deb >/dev/null 2>&1; then
    DEB_DIR="$STAGE_ROOT/deb"
    mkdir -p \
        "$DEB_DIR/DEBIAN" \
        "$DEB_DIR/usr/lib/rustcad" \
        "$DEB_DIR/usr/bin" \
        "$DEB_DIR/usr/share/applications" \
        "$DEB_DIR/usr/share/icons/hicolor/128x128/apps" \
        "$DEB_DIR/usr/share/doc/rustcad"
    cp "$APP_BIN" "$DEB_DIR/usr/lib/rustcad/RustCAD"
    cp "$MCP_BIN" "$DEB_DIR/usr/lib/rustcad/cad-mcp"
    chmod +x "$DEB_DIR/usr/lib/rustcad/RustCAD" "$DEB_DIR/usr/lib/rustcad/cad-mcp"
    cp demo.rcad README.md LICENSE "$DEB_DIR/usr/share/doc/rustcad/"
    cp crates/cad-app/assets/icons/LICENSE-tabler "$DEB_DIR/usr/share/doc/rustcad/LICENSE-tabler.txt"
    cp crates/cad-app/assets/icons/LICENSE-lucide "$DEB_DIR/usr/share/doc/rustcad/LICENSE-lucide.txt"
    cp packaging/linux/rustcad.png "$DEB_DIR/usr/share/icons/hicolor/128x128/apps/rustcad.png"
    cp packaging/linux/rustcad.desktop "$DEB_DIR/usr/share/applications/rustcad.desktop"
    cat > "$DEB_DIR/usr/bin/rustcad" <<'LAUNCH'
#!/bin/sh
exec /usr/lib/rustcad/RustCAD "$@"
LAUNCH
    chmod +x "$DEB_DIR/usr/bin/rustcad"

    INSTALLED_SIZE="$(du -sk "$DEB_DIR/usr" | cut -f1)"
    cat > "$DEB_DIR/DEBIAN/control" <<CONTROL
Package: rustcad
Version: ${VERSION}
Section: graphics
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_SIZE}
Depends: libc6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-6, libxcursor1, libxi6, libxrandr2, libgl1, libegl1, libvulkan1
Recommends: cups-client, fonts-noto-cjk
Maintainer: RustCAD <rustcad@localhost>
Description: RustCAD lightweight 2D CAD desktop application
 RustCAD is a lightweight 2D CAD application written in Rust with DXF import/export,
 printing, PDF export, AI assistant and MCP integration.
CONTROL
    DEB_FILE="$OUT/RustCAD-${VERSION}-linux-${DEB_ARCH}.deb"
    dpkg-deb --build --root-owner-group "$DEB_DIR" "$DEB_FILE" >/dev/null
    echo "生成 Debian 包：$DEB_FILE"
else
    echo "提示：未找到 dpkg-deb，跳过 .deb 打包（Ubuntu/Debian 可安装 dpkg-dev）"
fi

# ---------- RPM ----------
if command -v rpmbuild >/dev/null 2>&1; then
    RPMBUILD_ROOT="$STAGE_ROOT/rpmbuild"
    rm -rf "$RPMBUILD_ROOT"
    mkdir -p "$RPMBUILD_ROOT/BUILD" "$RPMBUILD_ROOT/RPMS" "$RPMBUILD_ROOT/SOURCES" "$RPMBUILD_ROOT/SPECS" "$RPMBUILD_ROOT/SRPMS"
    if rpmbuild -bb \
        --define "_topdir $RPMBUILD_ROOT" \
        --define "rustcad_version $VERSION" \
        --define "rustcad_bin_dir $TARGET_DIR/release" \
        --define "rustcad_source_dir $ROOT" \
        packaging/linux/rustcad.spec >/tmp/rustcad_rpmbuild.log 2>&1; then
        RPM_FILE="$(find "$RPMBUILD_ROOT/RPMS" -name '*.rpm' | head -1)"
        if [[ -n "$RPM_FILE" ]]; then
            RPM_OUT="$OUT/RustCAD-${VERSION}-linux-${ARCH}.rpm"
            cp -f "$RPM_FILE" "$RPM_OUT"
            echo "生成 RPM 包：$RPM_OUT"
        fi
    else
        echo "RPM 打包失败：" >&2
        tail -40 /tmp/rustcad_rpmbuild.log >&2
        exit 1
    fi
else
    echo "提示：未找到 rpmbuild，跳过 .rpm 打包（Rocky/Fedora 可安装 rpm-build）"
fi

# ---------- AppImage（可选） ----------
if command -v appimagetool >/dev/null 2>&1; then
    APPDIR="$STAGE_ROOT/RustCAD.AppDir"
    mkdir -p \
        "$APPDIR/usr/bin" \
        "$APPDIR/usr/lib/rustcad" \
        "$APPDIR/usr/share/applications" \
        "$APPDIR/usr/share/icons/hicolor/128x128/apps"
    cp "$APP_BIN" "$APPDIR/usr/lib/rustcad/RustCAD"
    cp "$MCP_BIN" "$APPDIR/usr/lib/rustcad/cad-mcp"
    chmod +x "$APPDIR/usr/lib/rustcad/RustCAD" "$APPDIR/usr/lib/rustcad/cad-mcp"
    cp packaging/linux/rustcad.png "$APPDIR/rustcad.png"
    cp packaging/linux/rustcad.png "$APPDIR/.DirIcon"
    cp packaging/linux/rustcad.png "$APPDIR/usr/share/icons/hicolor/128x128/apps/rustcad.png"
    cp packaging/linux/rustcad.desktop "$APPDIR/rustcad.desktop"
    cp packaging/linux/rustcad.desktop "$APPDIR/usr/share/applications/rustcad.desktop"
    cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/lib/rustcad/RustCAD" "$@"
APPRUN
    chmod +x "$APPDIR/AppRun"
    ln -sf AppRun "$APPDIR/usr/bin/RustCAD"
    APPI_ARCH="$ARCH"
    case "$ARCH" in
        aarch64|arm64) APPI_ARCH="aarch64" ;;
        x86_64|amd64) APPI_ARCH="x86_64" ;;
    esac
    APPIMAGE_FILE="$OUT/RustCAD-${VERSION}-linux-${ARCH}.AppImage"
    if ARCH="$APPI_ARCH" appimagetool "$APPDIR" "$APPIMAGE_FILE" >/dev/null 2>&1; then
        echo "生成 AppImage：$APPIMAGE_FILE"
    else
        echo "提示：appimagetool 运行失败（常见原因：缺少 FUSE，可设置 APPIMAGE_EXTRACT_AND_RUN=1 后重试）"
    fi
else
    echo "提示：未找到 appimagetool，跳过 AppImage 打包（可选安装 appimagetool / linuxdeploy）"
fi

echo "完成。输出目录：$OUT"
ls -lh "$OUT" | grep -E "linux|AppImage|deb|rpm" || true
