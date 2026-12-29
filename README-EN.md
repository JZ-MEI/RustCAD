# RustCAD

RustCAD is a lightweight 2D CAD desktop application written in Rust for Windows and Linux. It covers drawing and editing, layers, dimensions, native project files, DXF import/export, printing/PDF export, multi-document tabs, an AI assistant, and real-time MCP integration.

User guide: [USER_GUIDE-EN.md](USER_GUIDE-EN.md) (English) · [USER_GUIDE.md](USER_GUIDE.md) (Chinese).  
中文 README: [README.md](README.md).

## Implemented Features

### Drawing & Editing
- Entities: line, polyline, rectangle, circle, arc, ellipse, point, text, spline, block reference (with ATTDEF definitions and ATTRIB values), raster image reference, PDF underlay (multi-page selection/opacity/missing-file notice), hatch (built-in pattern library and island detection), table, dimension, leader, revision cloud
- Editing: move, copy, rotate, scale, mirror, offset, trim, extend, break, stretch, fillet, chamfer, rectangular/polar array, explode, match properties, delete, clear, undo/redo with transactional history
- Selection & aids: pick, window/crossing box selection, select all, grip editing; endpoint/midpoint/center/intersection object snap, grid snap, ortho, polar tracking, dynamic input
- Command line: type anywhere outside input fields to enter the command line, coordinate parsing (`x,y`, `@dx,dy`, `distance<angle`, single value), command history (F2), repeat last command with Space/Enter
- Right-click canvas context menu: finish/cancel command, cut/copy/paste/delete, select all, zoom fit, repeat last command

### Layers, Properties & Annotations
- Layers: create/delete, current layer, color/linetype/lineweight/transparency, show/hide, lock/unlock, move selection to layer
- Properties panel: edit selected geometry and style; multi-line text content; table rows/columns, row height/column width, text height, rotation and cell editing (quick row/column add/remove with existing cells preserved); hatch pattern library, angle/spacing and island mode; PDF underlay page selection and opacity
- Style manager: text style (font family, height, width factor, oblique angle), named dimension styles (text height, arrow size, extension offset/overshoot, precision; new dimensions use the current style), leader style, table style; canvas renders text with the font family, while PDF/printing fully apply font family, width factor and oblique angle
- Annotations: linear, aligned, angular, radial, diameter, arc length, ordinate and continue dimensions; leader, revision cloud, hatch and table
- Hatch: built-in ANSI31/32/33/37/38, CROSS, NET, HONEYCOMB, TRIPLE, DIAGONAL, HORIZONTAL, VERTICAL pattern library plus traditional parallel/cross lines; automatically detects closed islands inside the boundary and supports Normal (even-odd nesting), Outer and Ignore island modes
- Associative dimensions: linear/aligned/angular/ordinate dimensions created on snapped endpoints/midpoints/centers, and radial/diameter/arc-length dimensions created by picking circles/arcs, update automatically when the measured geometry moves or changes (association can be removed); block attribute values are editable in Properties, and attribute definitions support add/remove/edit, default value, position, height and visibility
- Parametric: parameters/expressions and geometric/dimensional constraint solving

### Files & Data
- Native `.rcad` project format (zip + manifest + binary geometry, with format versioning and migration)
- DXF import: background thread + progress window + warning list; supports LINE / CIRCLE / ARC / LWPOLYLINE / POLYLINE / POINT / TEXT / MTEXT, block definitions and INSERT (with ATTDEF definitions, ATTRIB values and rectangular arrays); unsupported HATCH / DIMENSION, nested INSERT, non-uniform INSERT scaling and external references are skipped with explicit warnings
- DXF export: R12 ASCII subset
- Recent files list (up to 8 entries)
- Autosave and crash recovery: fixed-folder (separate recovery copies) and overwrite-source modes, custom recovery directory, multi-file recovery/delete-ignore on startup
- Multi-document tabs: new/open/switch/close, unsaved dot indicator, close confirmation, saving named dirty tabs on exit
- System resource monitor: dedicated right-side tab showing system CPU/physical memory/commit memory/system disk and RustCAD process CPU/working set/private memory/peak working set/handles/uptime (refreshed about every 0.5 s; native Windows APIs, Linux `/proc` + `statvfs`)

### UI & Interaction
- Multi-tab Ribbon toolbar (File/Home/Draw/Modify/Annotate/Insert/Parametric/View/Manage/Output/Collaborate), quick actions, command and status bars
- Left Layer Properties panel and right Properties / AI Assistant / System Resources panel: toggle from the right icon rail, both content panels resizable with remembered width
- Themes and appearance: dark/light/system, accent colors, density, corner radius, UI scale, font size, animations, Ribbon icon size
- Canvas: multiple background presets (including light canvas), grid/axis/coordinate HUD, crosshair and pickbox
- Notifications and safety: toast messages, unsaved close confirmation, autosave recovery dialog

### Rendering & Performance
- Custom `eframe::wgpu` line pipeline: screen-space quad widening, linetype patterns, floating origin for large coordinates
- Viewport culling and zoom-aware tessellation, line buffer budget protection (truncation with on-screen notice when exceeded)
- Text layout cache (content/size/color) with viewport culling; raster image texture cache with entry/memory limits
- Cached raster print preview so large drawings do not freeze or crash
- Large-drawing performance benchmark and viewport culling regression tests

### Printing & PDF
- Print preview: page setup (paper/landscape-portrait/margins), cached texture preview
- Native Windows printing: system print dialog for printer, copies and properties, vector GDI output with Chinese text support
- Linux printing: temporary PDF via system `lp` (CUPS)
- PDF export: vector wireframe, styled text (font family, width factor, oblique angle; Chinese converted to outlines), embedded raster images and PDF underlays (rasterized in print preview)
- Layouts and multi-page printing: layout/viewport preview and editing; export a multi-page PDF for all layouts (each viewport mapped by scale and clipped to its bounds); Publish PDF automatically emits all layouts when layouts exist

### AI & MCP
- Built-in AI assistant: OpenAI-compatible Chat Completions + tool calls only, SSE streaming, multiple model profiles, available-model query, bottom model selector, stop generation, confirmation for sensitive actions, unread indicator
- MCP service: standalone `cad-mcp` process exposing Streamable HTTP `/mcp` with Bearer Token authentication; default port `47921`; GUI starts/stops it automatically and bridges tool calls to the live document (changes repaint immediately and share undo history)
- MCP tooling: 30 tools (toolset version v1.0, `/health` returns `toolset_version`), failure dialog for port conflicts, port/token editing and reset in settings, copyable client configuration

### Packaging & Platforms
- Windows: Inno Setup installer and portable zip (with `RustCAD.exe` and `cad-mcp.exe`)
- Linux: portable tar.gz and RPM built on a Rocky 9 baseline, plus a deb compatible with Debian 12+/Ubuntu 22.04+; Linux Dockerfile and GitHub Actions workflow provided
- Linux adaptations for system monitoring, MCP child-process lifecycle and printing via CUPS

### Current Limitations
- DXF import does not yet support HATCH, DIMENSION, etc. (listed in import warnings); nested INSERT, non-uniform INSERT scaling and xrefs are skipped with warnings
- Canvas text supports font family and oblique (approximated as italic); width factor only affects layout/centering, while exact horizontal scaling and arbitrary oblique angles are applied in PDF/printing
- Associative dimensions are created via endpoint/midpoint/center snaps; intersection snaps and continue dimensions are not associated yet; hatch patterns are a built-in library of common line patterns without custom `.pat` files or SOLID fills; PDF underlays use a pure-Rust renderer and do not support encrypted/password-protected PDFs yet; table cell merge/formulas are not supported
- Direct printing still fits model space to a single page; use "Export all layouts as multi-page PDF" or Publish PDF for multiple pages
- AppImage packaging is optional and not produced by default; real Linux printers and older Debian 11/Ubuntu 20.04 compatibility still need validation in corresponding environments


## Tech Stack

- **Language / Toolchain**: Rust 1.85+ (edition 2024)
- **GUI**: eframe / egui 0.32; entities are rendered by a custom `eframe::wgpu` line pipeline (screen-space quad expansion, floating origin)
- **Geometry & Documents**: `f64` geometry, slotmap + UUID v7, transactional undo/redo, rstar spatial index, proptest property tests
- **IO**: native `.rcad` format (zip + manifest + postcard), DXF import (`dxf` crate), and a custom R12 DXF exporter
- **Text & PDF**: cosmic-text + glyphon on canvas, ttf-parser for converting Chinese PDF text to vector outlines, image for raster decoding/JPEG embedding
- **AI / MCP**: built-in AI assistant supports OpenAI-compatible Chat Completions + tool calls; `cad-mcp` is a standalone binary (rmcp + tokio + axum, Streamable HTTP + Bearer Token)

## Architecture Constraints

- `cad-core` must not depend on GUI or async runtimes; geometry and transaction APIs are exposed through library interfaces
- The GUI process must not embed a tokio runtime or an MCP server
- `cad-mcp` types stay inside the `cad-mcp` crate; tools are thin wrappers over `cad-core` / `cad-io` transaction APIs
- All document modifications must go through `Document::transact` so undo/redo and spatial indexes remain consistent
- New dependencies require a documented purpose and an assessment of binary size and licensing

## Workspace Layout

| Path | Responsibility |
|---|---|
| `crates/cad-core` | Geometry primitives, entities/annotations/blocks/tables/hatches, document model, transactions/undo, spatial index, object snapping, constraint solver |
| `crates/cad-io` | Native `.rcad` read/write, manifest and version migration, DXF import (blocks/INSERT/MTEXT, etc.), R12 DXF export |
| `crates/cad-render` | wgpu line/grid/image rendering, scene snapshots, viewport culling, text layout cache, tessellation |
| `crates/cad-app` | eframe desktop app: UI, commands, document tabs, autosave, AI assistant, MCP process management, system resource monitor, printing/PDF |
| `crates/cad-mcp` | Standalone MCP service: Streamable HTTP `/mcp`, Bearer Token authentication, local GUI bridge, tool implementations |
| `packaging/windows` | Windows Inno Setup packaging configuration and assets |
| `packaging/linux` | Linux packaging scripts, RPM spec, desktop entry, icon, Dockerfile |
| `.github/workflows` | GitHub Actions build workflow |

### `cad-app` Modules

- `main.rs`: entry point, `CadApp` state, command parsing, canvas interaction and render callbacks
- `ui.rs`: title bar, Ribbon, side panels, dialogs, status bar, and other UI
- `tabs.rs`: multi-document tab state and open/switch/close/save-on-exit logic
- `agent.rs`: built-in AI assistant (OpenAI-compatible client, tools, panel UI)
- `settings.rs`: global settings persistence (Windows `%APPDATA%/RustCAD/settings.ini`; Linux `~/.rustcad/settings.ini`)
- `print/mod.rs`, `print/win.rs`: print page setup, preview cache, PDF output (single-page and multi-page layouts), and native Windows printing
- `mcp/mod.rs`, `mcp/service.rs`, `mcp/bridge.rs`: `cad-mcp` child process management and local GUI bridge
- `sys_monitor.rs`: system and current-process resource sampling (native Windows APIs / Linux `/proc` + `statvfs`)
- Others: `field.rs`, `image_export.rs`, `icons.rs`, `app_icon.rs`, `assets/`

## Build Environment

### Windows
Requires Rust (MSVC toolchain) and Visual Studio C++ Build Tools; release packaging additionally requires Inno Setup 6. Build `cad-app` and `cad-mcp` with Cargo and keep both binaries in the same directory (the GUI automatically launches the `cad-mcp.exe` located beside it).

### Linux
Requires Rust 1.85+, C/C++ build tools, pkg-config, and development packages for X11/Wayland, xkbcommon, OpenGL/EGL, and Vulkan; installing Noto CJK fonts is recommended for Chinese text. See `packaging/linux/README.txt` for dependencies and build details.

Linux release notes:
- For artifacts compatible with Fedora / RHEL, build on a distribution with an older glibc baseline (e.g., Rocky Linux 9 / AlmaLinux 9);
- The GUI can run through WSLg or a regular desktop environment;
- Printing sends a temporary PDF through the system `lp` (CUPS); the system monitor reads `/proc` and `statvfs`.

## Testing & Quality Checks

Before submitting changes, pass:

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`

Tests cover geometry properties, transactions/undo, native project round-trips and migrations, DXF import, tessellation/viewport culling, AI tools, MCP bridge, print preview/PDF, and system resource parsing. Large-drawing performance benchmarks live in `crates/cad-app/tests/large_drawing_perf.rs` (ignored by default; run manually in Release mode when needed).

## Packaging & Release

- **Windows**: Compile `packaging/windows/rustcad.iss` with Inno Setup 6 to build the installer; the portable package consists of the release binaries and required runtime assets. Packaging outputs go to `dist/` and are not tracked by version control.
- **Linux**: Use `packaging/linux/build.sh` to produce the portable tarball, Debian package, and RPM package; AppImage generation is optional. Packaging configuration lives in `packaging/linux/`, and the Dockerfile and GitHub Actions workflow provide reproducible build environments.

## Development Conventions

- Keep geometry, document, and IO logic in `cad-core` / `cad-io`; the GUI and MCP reuse the same transaction APIs
- Long-running work (file import, network requests, print preparation) must not block the GUI main thread
- Keep formatting, clippy, and workspace tests green before committing

## Third-Party Assets

UI icons come from Tabler Icons (MIT) and Lucide (ISC); license files are located in `crates/cad-app/assets/icons/`.

## License

This project is licensed under the [Apache License, Version 2.0](LICENSE). Third-party icon assets are covered by their own licenses under `crates/cad-app/assets/icons/`.
