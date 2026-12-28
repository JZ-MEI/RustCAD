RustCAD Linux 构建环境说明
==========================

支持的 Linux 环境：Ubuntu 22.04/24.04、Debian 12+（x86_64 / aarch64 理论可用，主要在 x86_64 验证）。

1. 安装系统依赖（Ubuntu/Debian）
   sudo apt-get update
   sudo apt-get install -y \
     build-essential pkg-config ca-certificates curl \
     libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
     libx11-dev libxi-dev libxcursor-dev libxrandr-dev libxext-dev \
     libgl1-mesa-dev libegl1-mesa-dev libvulkan-dev libfontconfig1-dev \
     dpkg-dev

   运行期图形依赖（如未安装桌面环境）：
     sudo apt-get install -y libgl1 libegl1 libvulkan1 mesa-vulkan-drivers \
       libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libx11-6 \
       libxcursor1 libxi6 libxrandr2

   中文显示建议安装 Noto CJK 或文泉驿字体（程序会自动查找常见路径）：
     sudo apt-get install -y fonts-noto-cjk
   或：
     sudo apt-get install -y fonts-wqy-zenhei fonts-wqy-microhei

2. 安装 Rust 1.85+（edition 2024）
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

3. 构建与打包
   bash packaging/linux/build.sh
   产物位于 dist/：
     RustCAD-<version>-linux-<arch>.tar.gz   便携包（解压后运行 RustCAD）
     RustCAD-<version>-linux-amd64.deb       Debian/Ubuntu 安装包（系统有 dpkg-deb 时生成）
     RustCAD-<version>-linux-<arch>.AppImage AppImage（PATH 中有 appimagetool 时生成）

   可选安装 appimagetool 后重新运行脚本即可额外生成 AppImage。
   若系统无 FUSE，可先设置 APPIMAGE_EXTRACT_AND_RUN=1 再执行 appimagetool。

4. 运行说明
   - 便携包：解压后执行 ./RustCAD；cad-mcp 可执行文件需与 RustCAD 位于同一目录（打包脚本已放好）。
   - deb：安装后命令行为 rustcad，也可从应用菜单启动；MCP 子进程由 RustCAD 自动拉起。
   - 打印：Linux 下当前通过系统 lp 命令（CUPS）打印为临时 PDF，请确保已安装 cups-client 并配置打印机；
     没有 Windows 风格的系统打印对话框。
   - 系统资源面板：Linux 下读取 /proc 与 statvfs，展示系统/进程 CPU、内存、磁盘、句柄数。
   - 字体：界面字体优先使用 DejaVu/Ubuntu/Noto 等；PDF 中文转曲使用 Noto CJK/WenQuanYi 等系统字体。
   - AppImage/deb 中的依赖声明仅覆盖常见运行库，具体发行版请按打包提示与实际报错补充。

5. 无图形环境/CI 自检
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
