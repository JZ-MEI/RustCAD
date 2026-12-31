# RustCAD

RustCAD 是一个使用 Rust 开发的轻量二维 CAD 桌面应用，支持 Windows、Linux 与 macOS，覆盖绘图、编辑、图层、标注、原生工程、DXF 导入导出、打印/PDF、多文档、AI 助手与 MCP 实时联动。

面向最终用户的操作说明见：[用户使用说明（USER_GUIDE.md）](USER_GUIDE.md)。

English docs: [README-EN.md](README-EN.md) · [USER_GUIDE-EN.md](USER_GUIDE-EN.md).

## 1.0.1 更新说明

RustCAD 1.0.1 为稳定性与跨平台打包更新；`.rcad` v11 与 MCP v1.0 的 1.0.0 冻结约定保持不变，无数据格式变更。

### 新增
- macOS 支持：Intel（x86_64）与 Apple Silicon（arm64）通用应用包（`RustCAD-1.0.1-macos-universal.zip` / `.dmg`），包含资源监视、中文字体回退、MCP 子进程退出监控与 GitHub Actions macOS 打包。
- GitHub Actions 完整打包：
  - Windows 工作流生成安装包 exe 与便携 zip
  - Linux 工作流生成 tar.gz / deb / rpm，并在 Rocky Linux 9 容器中编译二进制以保持 glibc 2.34 基线
  - macOS 工作流生成通用 zip / dmg

### 修复
- 修复 Linux 目录加载错误类型在测试中的跨平台兼容问题。
- 修复 MCP 契约快照测试在 Windows CRLF 检出下失败的问题。
- 修复 Debian 包未声明 libc6 最低版本的问题（现要求 `libc6 (>= 2.34)`）。
- 修复 GitHub Actions Linux 构建依赖缺失（启用 Rocky 9 CRB 仓库安装 `libxkbcommon-x11-devel`）。

### 升级说明
- 与 1.0.0 完全兼容，直接安装 1.0.1 覆盖即可；旧版本 `.rcad` 文件继续自动迁移到 v11。

## 1.0.0 更新说明

RustCAD 1.0.0 是首个稳定版本：核心工作流、原生工程格式与 MCP 工具接口均已冻结。

### 版本与兼容性承诺
- 原生 `.rcad` 工程格式冻结为 **v11**：支持 v1–v11 历史文件逐级自动迁移，保存始终写入 v11；高于当前版本的文件会提示升级 RustCAD 后再打开。
- MCP 工具接口冻结为 **v1.0**（30 个工具）：工具名、参数、成功返回字段在 1.x 内保持向后兼容；契约快照纳入自动化测试。
- 1.x 版本仅做向后兼容新增；破坏性变更必须提升主版本号并更新迁移/契约文档。

### 自 0.8.0 以来的主要功能
- 布局/视口编辑与按布局输出多页 PDF，发布 PDF 在存在布局时自动分页输出。
- 文字样式完整渲染：字体族（画布/PDF/打印）、宽度因子与倾斜角（PDF/打印完整应用）。
- 块属性（ATTDEF / ATTRIB）：属性定义与实例值编辑、块展开渲染、DXF 块属性导入。
- 关联标注与命名标注样式管理（`DIMSTYLE`），被标注几何修改后标注自动更新。
- PDF 底图：页码切换、位置/尺寸/旋转/不透明度、后台线程渲染、缺失/失败提示与 PDF/打印嵌入。
- HATCH 图案库（ANSI31/32/33/37/38、CROSS、NET、HONEYCOMB、TRIPLE、DIAGONAL、HORIZONTAL、VERTICAL）与孤岛检测（普通/外部/忽略）。
- 稳定性与性能：打印预览、PDF 导出、批量发布、自动保存后台线程执行；文件日志轮转、panic hook 与崩溃日志；`.rcad`/DXF/PDF/图像大小限制；撤销历史累计条数上限；PDF 底图异步渲染。
- DXF 兼容性矩阵与回归样例；12 万实体与长时运行稳定性 Release 基准。

### 升级说明
- 旧版本 `.rcad` 文件打开时会自动迁移到 v11，建议升级前先备份重要图纸。
- 默认配置与 MCP Token 会保留；设置文件路径不变。
- Windows 安装包尚未进行代码签名，安装时可能出现 SmartScreen 提示；Linux 安装包未做发行版仓库签名。

### 当前已知限制
- DXF 导入暂不支持 HATCH、DIMENSION、ELLIPSE、SPLINE、LEADER、IMAGE 等实体（会在导入提示中列出）；嵌套 INSERT/非等比缩放 INSERT/外部参照会跳过并告警；导出为 R12 子集，不导出块引用/块属性与线宽透明度，详见下方「DXF 兼容性矩阵」。
- 画布文字支持字体族与倾斜（斜体近似），宽度因子仅参与排版/居中；字形水平缩放与任意倾斜角在 PDF/打印中完整生效。
- 关联标注通过端点/中点/圆心捕捉建立，交点捕捉与连续标注暂不建立关联；填充图案为内置常用线型图案库，暂不支持自定义 `.pat` 文件与 SOLID 实体填充；PDF 底图依赖纯 Rust 渲染器，加密/密码保护 PDF 暂不支持；表格暂不支持合并单元格/公式。
- 直接打印仍为模型空间单页自适应，多页布局请使用「按布局输出多页 PDF」或发布 PDF；手动保存与 MCP 保存为同步执行以确保结果可靠，Windows 系统打印对话框/GDI 打印在主线程执行。
- AppImage 打包为可选能力，当前默认构建未包含；Linux 真实打印机与较老 Debian 11/Ubuntu 20.04 兼容性需在对应环境进一步验证。
- macOS 应用为 ad-hoc 签名、未做 Apple 开发者签名与公证，首次启动可能触发 Gatekeeper 提示；需在 macOS 11+（Intel 或 Apple Silicon）运行。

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
- DXF 导入：后台线程 + 进度窗口 + 告警列表；支持 LINE / CIRCLE / ARC / LWPOLYLINE / POLYLINE / POINT / TEXT / MTEXT、块定义与 INSERT（含 ATTDEF 属性定义、ATTRIB 属性值与矩形阵列）；详细支持范围见下方「DXF 兼容性矩阵」，不支持的实体与 INSERT 变体会跳过并明确告警
- DXF 导出：R12 ASCII 子集
- 最近打开列表（最多 8 条）
- 自动保存与崩溃恢复：支持固定目录（独立恢复副本）与直接覆盖源文件两种模式、自定义恢复目录、启动时多文件恢复/忽略删除；自动保存在后台线程写入，不阻塞编辑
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
- 打印预览：页面设置（纸张/横向纵向/边距）、后台线程计算位图并缓存纹理、完成后自动刷新显示
- Windows 原生打印：系统打印对话框选择打印机、份数与属性，GDI 矢量输出，支持中文
- Linux 打印：通过系统 `lp`（CUPS）输出临时 PDF
- PDF 输出：矢量线框、样式化文字（字体族、宽度因子、倾斜角；中文转曲）、光栅图像与 PDF 底图嵌入（打印预览同步光栅化底图）；单页/多页布局/批量发布 PDF 均在后台线程执行，带状态与结果提示，批量发布部分失败会弹出失败清单
- 布局与多页打印：布局/视口预览与编辑，按文档中的全部布局输出多页 PDF（每个视口按比例映射并裁剪到视口范围）；“发布 PDF”在存在布局时自动输出多页布局

### AI 与 MCP
- 内置 AI 助手：仅 OpenAI 兼容 Chat Completions + 工具调用，SSE 流式响应、多模型配置、查询可用模型、底部模型下拉切换、停止生成、敏感操作确认、未读标记
- MCP 服务：独立 `cad-mcp` 进程提供 Streamable HTTP `/mcp` + Bearer Token 鉴权；默认端口 `47921`；GUI 自动启动/停止并可实时操作当前窗口文档（修改立即刷新画布并进入同一撤销历史）
- MCP 配套：30 个工具（接口版本 v1.0，`/health` 返回 `toolset_version`）、端口被占用等失败提示框、设置页端口/Token 修改与重置、复制客户端配置

### 打包与平台
- Windows：Inno Setup 安装包、便携 zip（含 `RustCAD.exe` 与 `cad-mcp.exe`）
- Linux：Rocky 9 基线构建的通用 tar.gz、RPM 包，以及兼容 Debian 12+/Ubuntu 22.04+ 的 deb 包；提供 Linux Dockerfile
- macOS：Intel（x86_64）与 Apple Silicon（arm64）通用二进制 `RustCAD.app`（zip / dmg），要求 macOS 11+；由 GitHub Actions macOS 构建
- 系统资源采样、MCP 子进程生命周期与打印均提供 Linux 适配（打印走 CUPS）

### 已知限制补充
- DXF 导入暂不支持 HATCH、DIMENSION、ELLIPSE、SPLINE、LEADER、IMAGE 等实体（会在导入提示中列出）；嵌套 INSERT/非等比缩放 INSERT/外部参照会跳过并告警；导出为 R12 子集，不导出块引用/块属性与线宽透明度，详见「DXF 兼容性矩阵」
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

## 接口与格式冻结（1.0）

### 原生工程格式（`.rcad` v11）

- 容器：zip 归档，固定包含 `manifest.json`（UTF-8 JSON）与 `geometry.bin`（postcard 二进制几何）。
- `manifest.json` 顶层字段固定为 `format_version`、`app`（`name` / `version`）、`document`、`geometry`（`file` / `encoding` / `count`）。
- `document` 字段固定为：`default_layer`、`layers`、`entity_styles`、`units`、`named_views`、`layer_states`、`markups`、`text_styles`、`current_text_style`、`leader_styles`、`current_leader_style`、`table_styles`、`current_table_style`、`layouts`、`current_layout`、`sheets`、`sheet_set_title`、`xrefs`、`constraints`、`parameters`、`block_definition_attributes`、`block_ref_attributes`、`dimension_associations`、`dimension_styles`、`current_dimension_style`、`pdf_underlay_pages`、`hatch_patterns`。
- `geometry.bin`：v4 起为 `GeometryPayload { entities: Vec<EntityData>, blocks: Vec<BlockData> }`；v1–v3 旧文件为 `Vec<EntityData>`，加载时自动迁移。
- 运行时附加元数据（块属性、关联标注锚点、HATCH 图案与孤岛、PDF 底图页码）以按块/实体 UUID 关联的侧车数组保存在 `manifest.document` 中，不改变既有 postcard 结构布局。
- 版本历史：

| 版本 | 主要变化 |
|---|---|
| v1 | 初始格式（图层、基础实体、`Vec<EntityData>` 几何） |
| v2 | 图层线型/线宽、`entity_styles` |
| v3 | 文字与尺寸标注实体 |
| v4 | 图层/实体透明度、块定义；几何改为 `GeometryPayload` |
| v5 | 单位、命名视图、图层状态、点实体 |
| v6 | 批注、文字/引线/表格样式、椭圆/引线/样条 |
| v7 | 布局视口、图纸集、外部参照、表格/填充/图像实体 |
| v8 | 参数与约束 |
| v9 | 文字样式 `font_family` |
| v10 | 块属性（ATTDEF/ATTRIB）、关联标注锚点、命名标注样式 |
| v11 | PDF 底图页码、HATCH 图案与孤岛；1.0 冻结版本 |

- 兼容策略：加载器支持 v1–v11 并逐级自动迁移；保存始终写入当前版本 v11；遇到高于当前版本的文件返回 `IoError::UnsupportedVersion`，提示用户升级 RustCAD 后再打开。1.x 后续版本仅允许通过“新增格式版本 + 单步迁移”保持向后兼容；修改既有字段语义或 `geometry.bin` 的 postcard 结构必须升级格式版本，几何枚举新增变体只允许追加在末尾。
- 冻结契约测试：`crates/cad-io/tests/format_contract.rs`、`crates/cad-io/tests/fixtures/format/v1.rcad`～`v11.rcad`、`crates/cad-io/tests/snapshots/`。

### MCP 工具接口（v1.0）

- 传输：Streamable HTTP，MCP 端点 `/mcp`，健康检查 `GET /health`（返回 `ok`、`service`、`version`、`toolset_version`、`transport`）；请求必须携带 `Authorization: Bearer <token>`。
- 冻结工具集（30 个）：`get_document_info`、`new_document`、`open_document`、`save_document`、`export_dxf`、`undo`、`redo`、`list_layers`、`create_layer`、`update_layer`、`delete_layer`、`list_entities`、`get_entity`、`create_line`、`create_polyline`、`create_rectangle`、`create_circle`、`create_arc`、`create_ellipse`、`create_point`、`create_text`、`create_spline`、`create_entities_batch`、`move_entities`、`copy_entities`、`rotate_entities`、`scale_entities`、`update_entity_style`、`delete_entities`、`clear_document`。
- 参数 Schema：使用 MCP `inputSchema`（JSON Schema）；名称与参数定义以 `crates/cad-mcp/contracts/tools_v1.json` 为冻结快照，由 `cargo test -p cad-mcp` 强制校验。
- 返回约定：成功结果统一为 JSON 文本，修改类工具包含 `"ok": true` 及结果字段；工具失败通过 MCP 工具错误（`isError=true`）返回中文错误文本，例如未知工具固定为 `未知工具：<name>`。
- 版本策略：`TOOLSET_VERSION = 1.0` 起冻结；1.x 仅允许向后兼容的新增（新增工具或可选字段）并同步更新契约快照与文档；工具重命名、删除、必填参数或返回结构的不兼容变更必须提升工具集主版本并在文档说明。
- 客户端配置示例：

```json
{
  "mcpServers": {
    "rustcad": {
      "type": "http",
      "url": "http://127.0.0.1:47921/mcp",
      "headers": {
        "Authorization": "Bearer <你的 Token>"
      }
    }
  }
}
```

## DXF 兼容性矩阵

> 回归样本位于 `crates/cad-io/tests/fixtures/dxf/`，由 `cargo test -p cad-io --test dxf_compat` 强制校验。样本覆盖 R12/AC1009、R2000/AC1015、LWPOLYLINE/MTEXT、块/ATTDEF/ATTRIB 以及不支持实体/异常 INSERT 场景。
>
> **1.0 决策**：DXF 导入不新增 `HATCH`、`DIMENSION`、`ELLIPSE`、`SPLINE`、`LEADER`、`IMAGE` 等实体支持，统一在兼容性矩阵中明确列为不支持并通过导入告警提示；导出继续使用 R12 子集并将复杂实体扁平化为基础图元。1.x 可按需求优先补充 `HATCH` / `DIMENSION` / `ELLIPSE` 导入与块/属性导出。

### 导入支持

| 类别 | 支持 | 简化/需注意 | 不支持（跳过并告警） |
|---|---|---|---|
| 基本图元 | `LINE`、`CIRCLE`、`ARC`、`POINT`、`POLYLINE`（2D） | `LWPOLYLINE`：保留顶点与闭合标志，bulge 圆弧段按直线段处理并告警 | 网格/多面体 `POLYLINE` |
| 文字 | `TEXT`（单行）、`MTEXT`（纯文本、`\P` 换行、`\U+XXXX` 转义） | `MTEXT` 字体/颜色/字高等格式控制码被剥离；对齐、旋转、字宽等文本样式不导入 | 非 ASCII 旧编码（GBK/ANSI_936）中文可能乱码，建议另存 UTF-8 或使用 `\U+XXXX` |
| 块与属性 | `BLOCK`、普通等比 `INSERT`（含旋转、矩形阵列）、`ATTDEF`、`ATTRIB` | 阵列超过 100×100 或 2000 个实例会截断并告警；块内组件变换只支持相似变换 | 块内嵌套 `INSERT`、非等比缩放 `INSERT`、缺失块定义、外部参照块；空标签属性定义 |
| 图层与样式 | 图层名、ACI 颜色、可见性、锁定、常见线型（`CONTINUOUS` / `DASHED` / `HIDDEN` / `CENTER` / `PHANTOM` / `DOT` 等按名称归类）、线宽（组码 370） | 未知线型回退为实线或随层并告警；仅支持 ACI 索引色 | 透明度、真彩色（24 位色）、自定义线型图案、标注样式/文字样式/表格样式表 |
| 标注/注释/填充 | — | — | `DIMENSION`、`HATCH`（导入告警提示，可在 RustCAD 中重新创建）；`MLEADER`、`ACAD_TABLE`、`IMAGE` |
| 其他实体 | — | — | `ELLIPSE`、`SPLINE`、`LEADER`、`3DFACE`、`SOLID`、`REGION` 等统一计入“其他实体”告警 |
| 文件格式 | ASCII DXF 文本（R12～R2018 常见写法），容忍 BOM、`\r\r\n`、孤立 `\r` | 单个文件上限 256 MiB | 二进制 DXF、DWG、加密/压缩归档 |

### 导出支持（R12 / AC1009 ASCII 子集）

| 图元 | 导出方式 | 说明 |
|---|---|---|
| `LINE` / `CIRCLE` / `ARC` / `POLYLINE` / `POINT` / `TEXT` | 原生 R12 实体 | `POLYLINE` 使用 `POLYLINE + VERTEX + SEQEND`；`TEXT` 仅写位置/字高/内容 |
| `ELLIPSE` / `SPLINE` | 96 段 / 采样 `POLYLINE` | 曲线被离散近似 |
| `DIMENSION` / `LEADER` / `TABLE` / `HATCH` / `IMAGE`（含 PDF 底图） | 展开为 `LINE` / `TEXT` | 标注数值与绘制结果保留为基本图元，不保留关联与语义；图像仅导出外框 |
| `BLOCK` 参照 | 跳过不导出 | `BLOCKS` 段为空；块定义、块属性与块引用不导出 |
| 图层/样式 | 图层名、ACI 颜色、可见性（负色号）、锁定标记、4 种内置线型；实体覆盖的颜色/线型 | 不导出线宽、透明度、真彩色、文字样式字体、标注样式 |

- **macOS**：`packaging/macos/build.sh` 使用 `lipo` 合并 `x86_64-apple-darwin` 与 `aarch64-apple-darwin` 构建产物为通用二进制，生成 `RustCAD.app` 与 `RustCAD-<version>-macos-universal.zip` / `.dmg`；应用为 ad-hoc 签名，首次打开可能需右键「打开」或移除隔离属性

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
| `.github/workflows` | GitHub Actions 构建工作流（Linux / Windows / macOS） |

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

测试覆盖几何属性、事务/撤销、原生格式往返与迁移（v1–v11 历史样例）、DXF 导入与大小限制、渲染离散/裁剪、PDF 底图异步渲染与错误边界、AI 工具、MCP 契约快照、打印预览/PDF 与系统资源解析。大图纸基准见 `crates/cad-app/tests/large_drawing_perf.rs`（默认忽略，按需以 Release 模式手动运行）：

```bash
cargo test --release -p cad-app --test large_drawing_perf -- --ignored --nocapture
```

基准包含 10 万基础图元流水线，以及 12 万实体新功能场景（块属性、关联标注、HATCH 图案与孤岛、PDF 底图异步渲染、读写/往返）和长时运行稳定性压力测试。Release 手动基准阈值与参考结果：

- 12 万实体场景构建 < 2s、PDF 底图后台渲染 < 10s、HATCH 孤岛展开 < 5s、保存/加载 `.rcad` < 10s
- 长时运行压力测试（20 轮编辑/撤销重做/场景/保存加载）：撤销深度不超过 200，进程常驻内存增长 < 256 MiB
- 最近一次 Windows 本机 Release 参考：120,201 实体场景构建约 21ms、保存 `.rcad` 约 113ms、加载约 83ms；长时压力测试 20 轮 RSS 峰值约 27 MiB
- 最近一次 Linux（Rocky 9 WSL）Release 参考：120,201 实体场景构建约 19ms、保存约 99ms、加载约 83ms；长时压力测试 20 轮 RSS 稳定

## 日志与诊断

- 运行日志写入 `%APPDATA%/RustCAD/logs/rustcad.log`（Linux：`~/.rustcad/logs/rustcad.log`），超过 4 MiB 启动时轮转为 `rustcad.log.1`；在终端运行时同时输出到 stderr，可用 `RUST_LOG` 覆盖日志级别。
- 崩溃由 panic hook 记录应用版本、系统、线程、位置、panic 信息与 backtrace 到日志文件。
- 「设置」窗口底部提供「打开日志目录」按钮，便于排查问题。
- PDF 底图首次渲染在后台线程执行，属性面板显示「正在后台渲染 / 渲染失败」状态，完成后画布自动刷新；PDF 文件上限 256 MiB、单张图像最大 16384×16384 且解码内存上限 256 MiB；`.rcad` 归档对 manifest/geometry 解压大小设上限，DXF 导入上限 256 MiB。
- 打开、保存、自动保存、DXF 导入、PDF 底图/图像解码失败等会在状态栏/Toast 中提示并记录日志。

### macOS
需要 macOS 11+、Xcode Command Line Tools 与 Rust（`rustup target add aarch64-apple-darwin x86_64-apple-darwin`）；使用 `packaging/macos/build.sh` 构建通用应用包，详见 `packaging/macos/README.txt`。配置文件与日志位于 `~/.rustcad/`（`settings.ini`、`logs/rustcad.log`）。

## 打包发布

- **Windows**：使用 Inno Setup 6 编译 `packaging/windows/rustcad.iss` 生成安装包；便携包由发布二进制与运行所需资源组成。打包产物输出到 `dist/`，不纳入版本管理。
- **Linux**：使用 `packaging/linux/build.sh` 生成通用 tar.gz、Debian 安装包、RPM 包；可选生成 AppImage。对应打包配置位于 `packaging/linux/`，Dockerfile 与 GitHub Actions 工作流用于提供可复现的构建环境。
- **macOS**：使用 `packaging/macos/build.sh` 生成 `RustCAD-<version>-macos-universal.zip` 与 `.dmg`（同时支持 x86_64 与 arm64）；本地无法交叉打包时可借助 GitHub Actions macOS runner。
- **GitHub Actions**：`.github/workflows/linux-build.yml` 生成 Linux tar.gz / deb / rpm，`.github/workflows/windows-build.yml` 生成 Windows 安装包 exe 与便携 zip，`.github/workflows/macos-build.yml` 生成 macOS 通用 zip / dmg；PR 阶段只执行格式、Clippy 与测试检查，推送到 `main`/`master` 或手动触发时打包并上传 artifact。

## 开发约定

- 几何、文档与 IO 能力优先沉淀在 `cad-core` / `cad-io`，GUI 与 MCP 复用同一套事务接口
- 耗时任务（文件导入、网络请求、PDF 底图渲染等）不得阻塞 GUI 主线程；当前 PDF 底图使用后台线程渲染并缓存
- 提交前保持 format、clippy 与 workspace 测试全部通过

## 第三方资源

界面图标来自 Tabler Icons（MIT）与 Lucide（ISC），许可文件位于 `crates/cad-app/assets/icons/`。

## 许可证

本项目基于 [Apache License 2.0](LICENSE) 开源发布。第三方图标资源的使用许可见 `crates/cad-app/assets/icons/`。

