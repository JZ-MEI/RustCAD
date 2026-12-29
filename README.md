# RustCAD

RustCAD 是一个使用 Rust 开发的轻量二维 CAD 桌面应用，支持 Windows 与 Linux，覆盖绘图、编辑、图层、标注、原生工程、DXF 导入导出、打印/PDF、多文档、AI 助手与 MCP 实时联动。

面向最终用户的操作说明见：[用户使用说明（USER_GUIDE.md）](USER_GUIDE.md)。

English docs: [README-EN.md](README-EN.md) · [USER_GUIDE-EN.md](USER_GUIDE-EN.md).

## 已实现功能

### 绘图与编辑
- 图元：直线、多段线、矩形、圆、圆弧、椭圆、点、文字、样条曲线、块参照（含属性定义 ATTDEF / 属性值 ATTRIB）、光栅图像参照、PDF 底图（多页页码/透明度/缺失提示）、图案填充（内置图案库与孤岛检测）、表格、标注、引线、修订云
- 编辑：移动、复制、旋转、缩放、镜像、偏移、修剪、延伸、打断、拉伸、圆角、倒角、矩形/环形阵列、分解、特性匹配、删除、清空、撤销/重做（事务历史）
- 选择与辅助：点选、窗选/交叉框选、全选、夹点编辑；端点/中点/圆心/交点对象捕捉、栅格捕捉、正交、极轴追踪、动态输入
- 命令行：任意非输入区域直接键入进入命令、坐标解析（`x,y`、`@dx,dy`、`距离<角度`、单数值）、命令历史（F2）、空格/回车重复上一命令
- 右键上下文菜单：结束/取消命令、剪切/复制/粘贴/删除、全选、缩放适配、重复上一命令

### 图层、特性与注释
- 图层：新建/删除、当前图层、颜色/线型/线宽/透明度、显示/隐藏、锁定/解锁、按选中对象切换图层
- 特性面板：选中实体几何与样式编辑；文字多行内容编辑；表格行列数/行高/列宽/字高/旋转角及单元格内容编辑（支持快速增删行列并保留已有单元格）；填充支持图案库切换、角度/间距、孤岛模式；PDF 底图支持页码切换与透明度调整
- 样式管理：文字样式（字体族、字高、宽度因子、倾斜角）、命名标注样式（文字高、箭头、界线偏移/超出、精度，新建标注应用当前样式）、引线样式、表格样式；画布按字体族渲染文字，PDF/打印按字体族、宽度因子与倾斜角完整渲染
- 标注与注释：线性、对齐、角度、半径、直径、弧长、坐标、连续标注，引线、修订云、填充与表格
- 图案填充：内置 ANSI31/32/33/37/38、CROSS、NET、HONEYCOMB、TRIPLE、DIAGONAL、HORIZONTAL、VERTICAL 图案库及传统平行线/交叉线；创建时自动检测边界内部闭合孤岛，支持普通（奇偶嵌套）/外部/忽略三种孤岛模式
- 关联标注：捕捉到实体端点/中点/圆心创建线性、对齐、角度、坐标标注，或点选圆/圆弧创建半径、直径、弧长标注后，被标注几何移动/修改时标注自动更新（可取消关联）；属性值可在特性面板编辑，属性定义支持增删改、默认值、位置、字高与可见性
- 参数化：参数/表达式管理、几何约束与尺寸约束求解

### 文件与数据
- 原生 `.rcad` 工程格式（zip + manifest + 二进制几何，带格式版本与迁移）
- DXF 导入：后台线程 + 进度窗口 + 告警列表；支持 LINE / CIRCLE / ARC / LWPOLYLINE / POLYLINE / POINT / TEXT / MTEXT、块定义与 INSERT（含 ATTDEF 属性定义、ATTRIB 属性值与矩形阵列）；不支持的 HATCH / DIMENSION、嵌套 INSERT、非等比缩放 INSERT、外部参照等会跳过并明确告警
- DXF 导出：R12 ASCII 子集
- 最近打开列表（最多 8 条）
- 自动保存与崩溃恢复：支持固定目录（独立恢复副本）与直接覆盖源文件两种模式、自定义恢复目录、启动时多文件恢复/忽略删除
- 多文档标签页：新建/打开/切换/关闭、未保存圆点、关闭确认、退出时保存已命名未保存标签页
- 系统资源监视：右侧独立标签页，展示系统 CPU/物理内存/提交内存/系统盘与 RustCAD 当前进程 CPU/工作集/私有内存/峰值工作集/句柄数/运行时间（约 0.5 秒刷新；Windows 原生 API，Linux `/proc` + `statvfs`）

### 界面与交互
- Ribbon 多标签工具栏（文件/常用/绘图/修改/注释/插入/参数化/视图/管理/输出/协作）、快捷入口、命令/状态栏
- 左侧「图层特性」面板、右侧「特性 / AI 助手 / 系统资源」面板：可点击最右侧图标栏打开/隐藏，两侧内容面板均可拖动调整宽度并记忆宽度
- 主题与外观：深色/浅色/跟随系统、多种强调色、界面密度、圆角、缩放、字号、动画、Ribbon 图标尺寸
- 画布：多种画布背景预设（含浅色画布）、栅格/坐标轴/坐标 HUD、十字光标与拾取框
- 权限与提示：Toast、未保存关闭确认、自动保存恢复对话框

### 渲染与性能
- 基于 `eframe::wgpu` 的自定义矢量线段管线：屏幕空间四边形扩宽、线型图案、浮动原点防大坐标抖动
- 视口裁剪与缩放分级离散、线段缓冲预算保护（超限时截断并显示界面提示）
- 文字排版缓存（内容/字号/颜色）与视口裁剪；光栅图像/PDF 底图纹理缓存（条目/内存上限）
- 打印预览缓存纹理化，大图纸缩放/预览不再卡顿或闪退
- 大图纸性能基准与视口裁剪回归测试

### 打印与 PDF
- 打印预览：页面设置（纸张/横向纵向/边距）、缓存纹理预览
- Windows 原生打印：系统打印对话框选择打印机、份数与属性，GDI 矢量输出，支持中文
- Linux 打印：通过系统 `lp`（CUPS）输出临时 PDF
- PDF 输出：矢量线框、样式化文字（字体族、宽度因子、倾斜角；中文转曲）、光栅图像与 PDF 底图嵌入（打印预览同步光栅化底图）
- 布局与多页打印：布局/视口预览与编辑，按文档中的全部布局输出多页 PDF（每个视口按比例映射并裁剪到视口范围）；“发布 PDF”在存在布局时自动输出多页布局

### AI 与 MCP
- 内置 AI 助手：仅 OpenAI 兼容 Chat Completions + 工具调用，SSE 流式响应、多模型配置、查询可用模型、底部模型下拉切换、停止生成、敏感操作确认、未读标记
- MCP 服务：独立 `cad-mcp` 进程提供 Streamable HTTP `/mcp` + Bearer Token 鉴权；默认端口 `47921`；GUI 自动启动/停止并可实时操作当前窗口文档（修改立即刷新画布并进入同一撤销历史）
- MCP 配套：30 个工具（接口版本 v1.0，`/health` 返回 `toolset_version`）、端口被占用等失败提示框、设置页端口/Token 修改与重置、复制客户端配置

### 打包与平台
- Windows：Inno Setup 安装包、便携 zip（含 `RustCAD.exe` 与 `cad-mcp.exe`）
- Linux：Rocky 9 基线构建的通用 tar.gz、RPM 包，以及兼容 Debian 12+/Ubuntu 22.04+ 的 deb 包；提供 Linux Dockerfile 与 GitHub Actions 工作流
- 系统资源采样、MCP 子进程生命周期与打印均提供 Linux 适配（打印走 CUPS）

### 当前限制
- DXF 导入暂不支持 HATCH、DIMENSION 等实体（会在导入提示中列出），嵌套 INSERT/非等比缩放 INSERT/外部参照会跳过并告警
- 画布文字支持字体族与倾斜（斜体近似），宽度因子仅参与排版/居中，字形水平缩放与任意倾斜角在 PDF/打印中完整生效
- 关联标注通过端点/中点/圆心捕捉建立，交点捕捉与连续标注暂不建立关联；填充图案为内置常用线型图案库，暂不支持自定义 `.pat` 文件与 SOLID 实体填充；PDF 底图依赖纯 Rust 渲染器，加密/密码保护 PDF 暂不支持；表格暂不支持合并单元格/公式
- 直接打印仍为模型空间单页自适应；多页布局请通过“按布局输出多页 PDF”或发布 PDF 输出
- AppImage 打包为可选能力，当前默认构建未包含；Linux 真实打印机与较老 Debian 11/Ubuntu 20.04 兼容性需在对应环境进一步验证


## 技术栈

- **语言/工具链**：Rust 1.85+（edition 2024）
- **GUI**：eframe / egui 0.32；实体绘制使用 `eframe::wgpu` 自定义线段管线（屏幕空间四边形扩宽、浮动原点）
- **几何与文档**：`f64` 几何、slotmap + UUID v7、事务化 undo/redo、rstar 空间索引、proptest 属性测试
- **IO**：`.rcad` 原生格式（zip + manifest + postcard）、DXF 导入（`dxf` crate）与自写 R12 导出
- **文字与 PDF**：cosmic-text + glyphon（画布）、ttf-parser（PDF 中文转曲）、image（图片解码/JPEG 嵌入）
- **AI/MCP**：内置 AI 助手支持 OpenAI 兼容 Chat Completions + 工具调用；`cad-mcp` 为独立二进制（rmcp + tokio + axum，Streamable HTTP + Bearer Token）

## 架构约束

- `cad-core` 不依赖 GUI / 异步运行时；几何与事务能力通过库接口对外暴露
- GUI 进程不引入 tokio，也不内嵌 MCP Server
- `cad-mcp` 类型只出现在 `cad-mcp` crate；工具薄封装 `cad-core` / `cad-io` 事务 API
- 所有文档修改必须经 `Document::transact`，保证可撤销/重做与索引一致
- 新增依赖需在开发评审中说明用途，并评估体积与许可

## Workspace 结构

| 路径 | 职责 |
|---|---|
| `crates/cad-core` | 几何原语、图元/标注/块/表格/填充、文档模型、事务/撤销、空间索引、捕捉、约束求解 |
| `crates/cad-io` | 原生 `.rcad` 读写、manifest 与版本迁移、DXF 导入（块/INSERT/MTEXT 等）与 R12 导出 |
| `crates/cad-render` | wgpu 线段/网格/图像渲染、场景快照、视口裁剪、文字排版缓存、离散化 |
| `crates/cad-app` | eframe 桌面应用：界面、命令、文档标签、自动保存、AI 助手、MCP 托管、系统资源监视、打印/PDF |
| `crates/cad-mcp` | 独立 MCP 服务：Streamable HTTP `/mcp`、Bearer Token 鉴权、GUI 本地桥接、工具实现 |
| `packaging/windows` | Windows Inno Setup 打包配置与资源 |
| `packaging/linux` | Linux 打包脚本、RPM spec、桌面文件、图标、Dockerfile |
| `.github/workflows` | GitHub Actions 构建工作流 |

### `cad-app` 模块划分

- `main.rs`：应用入口、`CadApp` 状态、命令解析、画布交互与渲染回调
- `ui.rs`：标题栏、Ribbon、左右面板、对话框、状态栏等界面
- `tabs.rs`：多文档标签页状态及切换/关闭/退出保存
- `agent.rs`：内置 AI 助手（OpenAI 兼容客户端、工具与面板 UI）
- `settings.rs`：全局设置持久化（Windows `%APPDATA%/RustCAD/settings.ini`，Linux `~/.rustcad/settings.ini`）
- `print/mod.rs`、`print/win.rs`：打印页面设置、预览缓存、PDF（单页与按布局多页）输出与 Windows 原生打印
- `mcp/mod.rs`、`mcp/service.rs`、`mcp/bridge.rs`：cad-mcp 子进程托管与 GUI 本地桥接
- `sys_monitor.rs`：系统与当前进程资源采样（Windows 原生 API / Linux `/proc` + `statvfs`）
- 其他：`field.rs`、`image_export.rs`、`icons.rs`、`app_icon.rs`、`assets/`

## 构建环境

### Windows
需要 Rust（MSVC 工具链）与 Visual Studio C++ Build Tools；发布打包额外需要 Inno Setup 6。使用 Cargo 构建 `cad-app` 与 `cad-mcp` 两个二进制，并保证它们位于同一目录（GUI 会自动拉起同目录的 `cad-mcp.exe`）。

### Linux
需要 Rust 1.85+、C/C++ 构建工具、pkg-config，以及 X11/Wayland、xkbcommon、OpenGL/EGL、Vulkan 开发库；中文字体建议安装 Noto CJK。具体依赖与构建方法见 `packaging/linux/README.txt`。

Linux 发布注意：
- 兼容 Fedora / RHEL 的产物应在 glibc 较旧的环境（如 Rocky Linux 9 / AlmaLinux 9）中构建；
- 图形界面可通过 WSLg 或桌面环境运行；
- 打印通过系统 `lp`（CUPS）输出临时 PDF；系统资源面板读取 `/proc` 与 `statvfs`。

## 测试与质量检查

代码提交前通过以下检查：

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`

测试覆盖几何属性、事务/撤销、原生格式往返与迁移、DXF 导入、渲染离散/裁剪、AI 工具、MCP 桥接、打印预览/PDF 与系统资源解析。大图纸性能基准见 `crates/cad-app/tests/large_drawing_perf.rs`（默认忽略，按需以 Release 模式手动运行）。

## 打包发布

- **Windows**：使用 Inno Setup 6 编译 `packaging/windows/rustcad.iss` 生成安装包；便携包由发布二进制与运行所需资源组成。打包产物输出到 `dist/`，不纳入版本管理。
- **Linux**：使用 `packaging/linux/build.sh` 生成通用 tar.gz、Debian 安装包、RPM 包；可选生成 AppImage。对应打包配置位于 `packaging/linux/`，Dockerfile 与 GitHub Actions 工作流用于提供可复现的构建环境。

## 开发约定

- 几何、文档与 IO 能力优先沉淀在 `cad-core` / `cad-io`，GUI 与 MCP 复用同一套事务接口
- 耗时任务（文件导入、网络请求、打印准备）不得阻塞 GUI 主线程
- 提交前保持 format、clippy 与 workspace 测试全部通过

## 第三方资源

界面图标来自 Tabler Icons（MIT）与 Lucide（ISC），许可文件位于 `crates/cad-app/assets/icons/`。

## 许可证

本项目基于 [Apache License 2.0](LICENSE) 开源发布。第三方图标资源的使用许可见 `crates/cad-app/assets/icons/`。

