#!/usr/bin/env bash
# RustCAD macOS 打包脚本：在 macOS 上构建 Intel(x86_64) + Apple Silicon(arm64) 通用二进制，
# 生成 RustCAD.app、macOS 通用 zip 与可选 dmg。
#
# 用法：bash packaging/macos/build.sh
# 环境变量：
#   SKIP_BUILD=1  跳过 cargo build，复用 target/<triple>/release 产物
#   MACOSX_DEPLOYMENT_TARGET  最低系统版本（默认 11.0）
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "错误：macOS 打包必须在 macOS 上执行（可参考 .github/workflows/macos-build.yml）" >&2
    exit 2
fi

VERSION="$(grep -m1 '^version = ' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
OUT="$ROOT/dist"
STAGE_ROOT="$OUT/macos-stage"
APP="$STAGE_ROOT/RustCAD.app"
TARGET_X86="x86_64-apple-darwin"
TARGET_ARM="aarch64-apple-darwin"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
    for target in "$TARGET_X86" "$TARGET_ARM"; do
        if ! rustup target list --installed 2>/dev/null | grep -qx "$target"; then
            rustup target add "$target"
        fi
        echo "==> 构建 macOS $target Release 二进制"
        cargo build --release --target "$target" -p cad-app -p cad-mcp
    done
fi

X86_APP="target/$TARGET_X86/release/cad-app"
X86_MCP="target/$TARGET_X86/release/cad-mcp"
ARM_APP="target/$TARGET_ARM/release/cad-app"
ARM_MCP="target/$TARGET_ARM/release/cad-mcp"
for bin in "$X86_APP" "$X86_MCP" "$ARM_APP" "$ARM_MCP"; do
    if [[ ! -f "$bin" ]]; then
        echo "错误：缺少构建产物 $bin，请先运行 cargo build --release --target <triple> -p cad-app -p cad-mcp" >&2
        exit 2
    fi
done

rm -rf "$STAGE_ROOT"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

# 合并为同时支持 x86_64 与 arm64 的通用二进制
lipo -create "$X86_APP" "$ARM_APP" -output "$APP/Contents/MacOS/RustCAD"
lipo -create "$X86_MCP" "$ARM_MCP" -output "$APP/Contents/MacOS/cad-mcp"
chmod +x "$APP/Contents/MacOS/RustCAD" "$APP/Contents/MacOS/cad-mcp"

cp README.md LICENSE "$APP/Contents/Resources/"
cp crates/cad-app/assets/icons/LICENSE-tabler "$APP/Contents/Resources/LICENSE-tabler.txt"
cp crates/cad-app/assets/icons/LICENSE-lucide "$APP/Contents/Resources/LICENSE-lucide.txt"

# 由现有 PNG 生成 .icns（sips / iconutil 不可用时跳过，不影响应用启动）
ICON_ENTRY=""
if command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
    ICONSET="$STAGE_ROOT/RustCAD.iconset"
    mkdir -p "$ICONSET"
    icon_ok=1
    for size in 16 32 128 256 512; do
        if ! sips -z "$size" "$size" packaging/linux/rustcad.png \
            --out "$ICONSET/icon_${size}x${size}.png" >/dev/null 2>&1; then
            icon_ok=0
            break
        fi
        if ! sips -z "$((size * 2))" "$((size * 2))" packaging/linux/rustcad.png \
            --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null 2>&1; then
            icon_ok=0
            break
        fi
    done
    if [[ "$icon_ok" -eq 1 ]] && iconutil -c icns "$ICONSET" \
        -o "$APP/Contents/Resources/rustcad.icns" >/dev/null 2>&1; then
        ICON_ENTRY="    <key>CFBundleIconFile</key><string>rustcad.icns</string>"
    fi
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
    <key>CFBundleDisplayName</key><string>RustCAD</string>
    <key>CFBundleExecutable</key><string>RustCAD</string>
    <key>CFBundleIdentifier</key><string>com.rustcad.app</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>RustCAD</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${VERSION}</string>
    <key>CFBundleVersion</key><string>${VERSION}</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.graphics-design</string>
    <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET}</string>
    <key>NSHighResolutionCapable</key><true/>
${ICON_ENTRY}
</dict>
</plist>
PLIST

# 验证通用二进制同时包含两种架构
for bin in "$APP/Contents/MacOS/RustCAD" "$APP/Contents/MacOS/cad-mcp"; do
    info="$(lipo -info "$bin")"
    echo "$info"
    if [[ "$info" != *"x86_64"* || "$info" != *"arm64"* ]]; then
        echo "错误：$bin 不是 x86_64 + arm64 通用二进制" >&2
        exit 1
    fi
done

# 无开发者证书时进行 ad-hoc 签名（Apple Silicon 要求可执行文件至少具备 ad-hoc 签名）
codesign --force --sign - "$APP/Contents/MacOS/cad-mcp" >/dev/null
codesign --force --sign - "$APP/Contents/MacOS/RustCAD" >/dev/null
codesign --force --sign - "$APP" >/dev/null

ZIP="$OUT/RustCAD-${VERSION}-macos-universal.zip"
rm -f "$ZIP"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"
echo "生成 macOS 通用 zip：$ZIP"

if command -v hdiutil >/dev/null 2>&1; then
    DMG_DIR="$STAGE_ROOT/dmg"
    rm -rf "$DMG_DIR"
    mkdir -p "$DMG_DIR"
    cp -R "$APP" "$DMG_DIR/"
    ln -s /Applications "$DMG_DIR/Applications"
    cp README.md LICENSE "$DMG_DIR/"
    DMG="$OUT/RustCAD-${VERSION}-macos-universal.dmg"
    rm -f "$DMG"
    hdiutil create -volname "RustCAD" -srcfolder "$DMG_DIR" -ov -format UDZO "$DMG" >/dev/null
    echo "生成 macOS 磁盘映像：$DMG"
fi

echo "完成。输出目录：$OUT"
ls -lh "$OUT" | grep -E "macos|dmg" || true
