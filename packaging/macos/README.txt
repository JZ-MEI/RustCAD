RustCAD macOS 构建与打包说明
============================

系统要求
- macOS 11.0 (Big Sur) 或更高版本
- Intel（x86_64）与 Apple Silicon（arm64）均通过同一份通用（Universal）二进制支持
- 本机构建需要安装 Xcode Command Line Tools（提供 clang、lipo、codesign、hdiutil 等工具）

安装 Rust 工具链
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  rustup target add aarch64-apple-darwin x86_64-apple-darwin

构建与打包
  bash packaging/macos/build.sh

产物（位于 dist/）：
  RustCAD-<version>-macos-universal.zip  包含 RustCAD.app（x86_64 + arm64 通用二进制）
  RustCAD-<version>-macos-universal.dmg  可选 dmg（在 macOS 上生成）

运行说明
- 解压 zip 或将 dmg 中的 RustCAD.app 拖入「应用程序」。
- cad-mcp 已放在 RustCAD.app/Contents/MacOS/ 下，GUI 会自动拉起。
- 当前为 ad-hoc 签名、未做 Apple 开发者签名与公证，首次启动若提示“无法验证开发者”：
    右键点击 RustCAD.app → 打开；
  或在终端执行：
    xattr -dr com.apple.quarantine /Applications/RustCAD.app
- 配置文件与日志位于 ~/.rustcad/（settings.ini、logs/rustcad.log、cad-mcp.log、autosave/）。
- 打印通过系统 lp（CUPS）输出临时 PDF。
