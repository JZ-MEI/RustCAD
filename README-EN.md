# RustCAD

RustCAD is a lightweight 2D CAD desktop application written in Rust for Windows, Linux and macOS. It covers drawing and editing, layers, dimensions, native project files, DXF import/export, printing/PDF export, multi-document tabs, an AI assistant, and real-time MCP integration.

User guide: [USER_GUIDE-EN.md](USER_GUIDE-EN.md) (English) · [USER_GUIDE.md](USER_GUIDE.md) (Chinese).  
中文 README: [README.md](README.md).

## 1.1.0 Release Notes

RustCAD 1.1.0 is a DXF compatibility enhancement release. The frozen 1.0.0 guarantees for `.rcad` v11 and MCP v1.0 remain unchanged, with no data-format changes.

### New
- DXF import: HATCH (including SOLID fills, built-in patterns, islands and OCS/elevation), DIMENSION (linear/aligned/angular/radial/diameter/ordinate with DIMSTYLE), ELLIPSE / SPLINE, LEADER and MLEADER, IMAGE (relative path resolution), ACAD_TABLE (embedded display block), nested INSERT and non-uniform scale baking, XREF (`.dxf`/`.rcad` loading; missing or DWG references become placeholder blocks that can be rebound), text/dimension style tables, legacy code-page decoding (GBK/Big5/Shift-JIS, etc.), `$INSUNITS`, frozen/locked/transparency/true-color layers, and arbitrary-axis OCS transforms with elevation.
- DXF export: complete R2000 table structure and handle graph (entity/table-entry owner handles 330, dynamic `$HANDSEED`, anonymous `*D` dimension display blocks, LAYER 290, STYLE/DIMSTYLE/VPORT/APPID/BLOCK_RECORD/OBJECTS), native ELLIPSE / SPLINE / HATCH / DIMENSION / MTEXT / LEADER / IMAGE (with IMAGEDEF), native XREF blocks with Preserve/Relative/Absolute path modes, and `\U+XXXX` escaping for non-ASCII text and symbol names.
- External reference & image path management: one dialog lists external references and image references (including images inside block definitions and missing counts), with rebind and relocate actions.
- SOLID fill rendering: SOLID hatches render as even-odd polygon fills on canvas, PDF, print preview and Windows GDI printing, using active-edge scanline triangulation cached in scene snapshots.
- Import details: invisible entities (group 60=1) are skipped with a summary warning, TEXT uses the second alignment point (11/21), MTEXT converts attachment points to text center, LEADER-associated MTEXT is merged back, `$TEXTSTYLE`/`$DIMSTYLE` become current styles, and unknown code pages are reported.

### Compatibility & upgrade notes
- Fully compatible with 1.0.1; install 1.1.0 directly over it. Old `.rcad` files continue to migrate to v11 automatically.
- Import behavior adjustments: invisible entities are skipped with a warning; LEADER-associated MTEXT is merged into `Leader.text`; non-ASCII layer/block/style names are read and written with `\U+XXXX` escapes.

## 1.0.1 Release Notes

RustCAD 1.0.1 is a stability and cross-platform packaging update. The frozen 1.0.0 guarantees for `.rcad` v11 and MCP v1.0 remain unchanged, with no data-format changes.

### New
- macOS support: universal Intel (x86_64) and Apple Silicon (arm64) app packages (`RustCAD-1.0.1-macos-universal.zip` / `.dmg`), including system resource monitoring, Chinese font fallback, MCP child-process exit monitoring, and GitHub Actions macOS packaging.
- Complete GitHub Actions packaging:
  - Windows workflow produces the installer exe and portable zip
  - Linux workflow produces tar.gz / deb / rpm, compiling binaries in a Rocky Linux 9 container to keep the glibc 2.34 baseline
  - macOS workflow produces the universal zip / dmg

### Fixes
- Fixed cross-platform compatibility of the Linux directory-loading error test.
- Fixed the MCP contract snapshot test failing on Windows CRLF checkouts.
- Fixed the Debian package not declaring a minimum libc6 version (now `libc6 (>= 2.34)`).
- Fixed missing GitHub Actions Linux build dependencies (enable the Rocky 9 CRB repository for `libxkbcommon-x11-devel`).

### Upgrade notes
- Fully compatible with 1.0.0; install 1.0.1 over it directly. Old `.rcad` files continue to migrate to v11 automatically.

## 1.0.0 Release Notes

RustCAD 1.0.0 is the first stable release: the core workflow, native project format and MCP tool interface are now frozen.

### Versioning & compatibility guarantees
- Native `.rcad` project format is frozen at **v11**: v1–v11 historical files migrate automatically step by step, saving always writes v11, and files newer than v11 prompt the user to upgrade RustCAD.
- MCP tool interface is frozen at **v1.0** (30 tools): tool names, arguments and success result fields remain backward compatible within 1.x; the contract snapshot is enforced by automated tests.
- 1.x releases only add backward-compatible changes; breaking changes require a major version bump and updated migration/contract documentation.

### Highlights since 0.8.0
- Layout/viewport editing and multi-page PDF export per layout; Publish PDF automatically emits all layouts when layouts exist.
- Full text style rendering: font family on canvas/PDF/printing, width factor and oblique angle fully applied in PDF/printing.
- Block attributes (ATTDEF / ATTRIB): editable definitions and instance values, block expansion rendering, and DXF block attribute import.
- DXF engineering compatibility: HATCH (built-in pattern library and islands; SOLID fills render as real polygon fills on canvas/PDF/print), DIMENSION (linear/aligned/angular/radial/diameter/ordinate with DIMSTYLE), ELLIPSE / SPLINE, LEADER, IMAGE (relative path resolution and missing-file warnings), nested INSERT and non-uniform scale baking, basic XREF loading (`.dxf` / `.rcad`; missing or DWG references become placeholder blocks that can be rebound), MLEADER / ACAD_TABLE (embedded display block) import, legacy code-page decoding (GBK/Big5/Shift-JIS etc.), `$INSUNITS`, frozen/locked/transparency/true-color layers and arbitrary-axis OCS transforms (including elevation); export upgraded to native ELLIPSE / SPLINE / HATCH / DIMENSION (with anonymous `*D` display blocks) / MTEXT / LEADER / IMAGE (with IMAGEDEF) and the complete R2000 table set (entity owner handles 330, dynamic `$HANDSEED`, STYLE / DIMSTYLE / VPORT / APPID / BLOCK_RECORD / OBJECTS), with non-ASCII text and symbol names escaped as `\U+XXXX`.
- Associative dimensions and named dimension styles (`DIMSTYLE`); dimensions update automatically when measured geometry changes.
- PDF underlays: page selection, position/size/rotation/opacity, background rendering with missing/failure notices, embedding in PDF/printing.
- HATCH pattern library (ANSI31/32/33/37/38, CROSS, NET, HONEYCOMB, TRIPLE, DIAGONAL, HORIZONTAL, VERTICAL) and island detection (Normal/Outer/Ignore).
- Stability & performance: print preview, PDF export, batch publish and autosave run on background threads; rotating file logs, panic hook and crash reports; size limits for `.rcad`/DXF/PDF/images; undo history total-edit budget; asynchronous PDF underlay rendering.
- DXF compatibility matrix with regression fixtures; 120k-entity and long-running stability Release benchmarks.

### Upgrade notes
- Older `.rcad` files migrate automatically to v11 on open; back up important drawings before upgrading.
- Default settings and the MCP token are preserved; settings file paths are unchanged.
- Windows installers are not code-signed yet and may trigger a SmartScreen warning; Linux packages are not repository-signed.

### Current Known Limitations
- DXF import: unknown HATCH patterns fall back to parallel lines; DIMENSION custom text overrides and DIMLFAC measurement scale are not preserved; ACAD_TABLE is restored via its embedded display block (not as an editable table); MLEADER extracts common leader/text structures; mesh/polyface POLYLINE, 3D/surface entities and unsupported underlays are still skipped with warnings. Export writes the complete R2000 table structure and native ELLIPSE/SPLINE/HATCH/DIMENSION/MTEXT/LEADER/IMAGE, while tables/PDF underlays/arc-length dimensions are still flattened into basic primitives; see the "DXF Compatibility Matrix".
- Canvas text supports font family and oblique (approximated as italic); width factor only affects layout/centering, while exact horizontal scaling and arbitrary oblique angles are fully applied in PDF/printing.
- Associative dimensions are created via endpoint/midpoint/center snaps; intersection snaps and continue dimensions are not associated yet; hatch patterns are a built-in library without custom `.pat` files or SOLID fills; PDF underlays do not support encrypted/password-protected PDFs yet; table cell merge/formulas are not supported.
- Direct printing still fits model space to a single page; use "Export all layouts as multi-page PDF" or Publish PDF for multiple pages; manual save and MCP save remain synchronous for reliable results, and the Windows print dialog/GDI printing runs on the main thread.
- AppImage packaging is optional and not produced by default; real Linux printers and older Debian 11/Ubuntu 20.04 compatibility still need validation in corresponding environments
- The macOS app is ad-hoc signed without Apple Developer signing/notarization and may trigger Gatekeeper on first launch; macOS 11+ on Intel or Apple Silicon is required.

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
- DXF import: background thread + progress window + warning list; supports LINE / CIRCLE / ARC / LWPOLYLINE (including bulge) / POLYLINE / POINT / TEXT / MTEXT, ELLIPSE / SPLINE, DIMENSION, LEADER, MLEADER, HATCH (including SOLID), ACAD_TABLE (embedded display block), IMAGE (relative path resolution), block definitions and INSERT (ATTDEF/ATTRIB, nested INSERT, non-uniform scale baking, rectangular arrays), XREF (`.dxf` / `.rcad`, placeholder block + manual rebind), text/dimension style tables, legacy code-page decoding, `$INSUNITS`, frozen/locked layers and OCS transforms; see the "DXF Compatibility Matrix" below for the full support scope
- DXF export: R2000 (AC1015) ASCII subset with complete tables (VPORT / LTYPE / LAYER / STYLE / VIEW / UCS / APPID / DIMSTYLE / BLOCK_RECORD / OBJECTS), native ELLIPSE / SPLINE / HATCH / DIMENSION / MTEXT / LEADER / IMAGE (with IMAGEDEF), block definitions / INSERT / ATTDEF / ATTRIB, lineweight, transparency and true color
- Recent files list (up to 8 entries)
- Autosave and crash recovery: fixed-folder (separate recovery copies) and overwrite-source modes, custom recovery directory, multi-file recovery/delete-ignore on startup; autosave writes on a background thread without blocking editing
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
- Print preview: page setup (paper/landscape-portrait/margins), bitmap computed on a background thread and cached as a texture, refreshed automatically when ready
- Native Windows printing: system print dialog for printer, copies and properties, vector GDI output with Chinese text support
- Linux printing: temporary PDF via system `lp` (CUPS)
- PDF export: vector wireframe, styled text (font family, width factor, oblique angle; Chinese converted to outlines), embedded raster images and PDF underlays (rasterized in print preview); single-page, multi-page layout and batch PDF publishing run on background threads with progress/result feedback, and partial batch failures open a failure list dialog
- Layouts and multi-page printing: layout/viewport preview and editing; export a multi-page PDF for all layouts (each viewport mapped by scale and clipped to its bounds); Publish PDF automatically emits all layouts when layouts exist

### AI & MCP
- Built-in AI assistant: OpenAI-compatible Chat Completions + tool calls only, SSE streaming, multiple model profiles, available-model query, bottom model selector, stop generation, confirmation for sensitive actions, unread indicator
- MCP service: standalone `cad-mcp` process exposing Streamable HTTP `/mcp` with Bearer Token authentication; default port `47921`; GUI starts/stops it automatically and bridges tool calls to the live document (changes repaint immediately and share undo history)
- MCP tooling: 30 tools (toolset version v1.0, `/health` returns `toolset_version`), failure dialog for port conflicts, port/token editing and reset in settings, copyable client configuration

### Packaging & Platforms
- Windows: Inno Setup installer and portable zip (with `RustCAD.exe` and `cad-mcp.exe`)
- Linux: portable tar.gz and RPM built on a Rocky 9 baseline, plus a deb compatible with Debian 12+/Ubuntu 22.04+; Linux Dockerfile provided
- macOS: universal Intel (x86_64) + Apple Silicon (arm64) `RustCAD.app` (zip / dmg), requiring macOS 11+, built by GitHub Actions macOS runners
- Linux adaptations for system monitoring, MCP child-process lifecycle and printing via CUPS

### Additional Known Limitations
- DXF import: unknown HATCH patterns fall back to parallel lines; DIMENSION custom text overrides and DIMLFAC measurement scale are not preserved; ACAD_TABLE is restored via its embedded display block (not as an editable table); MLEADER extracts common leader/text structures; mesh/polyface POLYLINE, 3D/surface entities and unsupported underlays are still skipped with warnings. Export writes the complete R2000 table structure and native ELLIPSE/SPLINE/HATCH/DIMENSION/MTEXT/LEADER/IMAGE, while tables/PDF underlays/arc-length dimensions are still flattened into basic primitives; see the "DXF Compatibility Matrix".
- Canvas text supports font family and oblique (approximated as italic); width factor only affects layout/centering, while exact horizontal scaling and arbitrary oblique angles are applied in PDF/printing
- Associative dimensions are created via endpoint/midpoint/center snaps; intersection snaps and continue dimensions are not associated yet; hatch patterns are a built-in library of common line patterns without custom `.pat` files or SOLID fills; PDF underlays use a pure-Rust renderer and do not support encrypted/password-protected PDFs yet; table cell merge/formulas are not supported
- Direct printing still fits model space to a single page; use "Export all layouts as multi-page PDF" or Publish PDF for multiple pages
- AppImage packaging is optional and not produced by default; real Linux printers and older Debian 11/Ubuntu 20.04 compatibility still need validation in corresponding environments


## Tech Stack

- **Language / Toolchain**: Rust 1.85+ (edition 2024)
- **GUI**: eframe / egui 0.32; entities are rendered by a custom `eframe::wgpu` line pipeline (screen-space quad expansion, floating origin)
- **Geometry & Documents**: `f64` geometry, slotmap + UUID v7, transactional undo/redo, rstar spatial index, proptest property tests
- **IO**: native `.rcad` format (zip + manifest + postcard), DXF import (`dxf` crate plus raw group-code scanning for HATCH/DIMENSION/MLEADER/ACAD_TABLE/table extras, with legacy code-page decoding), and a custom full R2000 DXF exporter
- **Text & PDF**: cosmic-text + glyphon on canvas, ttf-parser for converting Chinese PDF text to vector outlines, image for raster decoding/JPEG embedding
- **AI / MCP**: built-in AI assistant supports OpenAI-compatible Chat Completions + tool calls; `cad-mcp` is a standalone binary (rmcp + tokio + axum, Streamable HTTP + Bearer Token)

## Architecture Constraints

- `cad-core` must not depend on GUI or async runtimes; geometry and transaction APIs are exposed through library interfaces
- The GUI process must not embed a tokio runtime or an MCP server
- `cad-mcp` types stay inside the `cad-mcp` crate; tools are thin wrappers over `cad-core` / `cad-io` transaction APIs
- All document modifications must go through `Document::transact` so undo/redo and spatial indexes remain consistent
- New dependencies require a documented purpose and an assessment of binary size and licensing

## Frozen Interfaces & Formats (1.0)

### Native project format (`.rcad` v11)

- Container: zip archive containing `manifest.json` (UTF-8 JSON) and `geometry.bin` (postcard binary geometry).
- Top-level `manifest.json` keys are fixed: `format_version`, `app` (`name` / `version`), `document`, `geometry` (`file` / `encoding` / `count`).
- `document` keys are fixed: `default_layer`, `layers`, `entity_styles`, `units`, `named_views`, `layer_states`, `markups`, `text_styles`, `current_text_style`, `leader_styles`, `current_leader_style`, `table_styles`, `current_table_style`, `layouts`, `current_layout`, `sheets`, `sheet_set_title`, `xrefs`, `constraints`, `parameters`, `block_definition_attributes`, `block_ref_attributes`, `dimension_associations`, `dimension_styles`, `current_dimension_style`, `pdf_underlay_pages`, `hatch_patterns`.
- `geometry.bin`: since v4 it is `GeometryPayload { entities: Vec<EntityData>, blocks: Vec<BlockData> }`; v1–v3 files use `Vec<EntityData>` and are migrated on load.
- Runtime sidecar metadata (block attributes, associative dimension anchors, HATCH patterns/islands, PDF underlay pages) is persisted as UUID-keyed arrays inside `manifest.document`, without changing the existing postcard structure layout.
- Version history:

| Version | Changes |
|---|---|
| v1 | Initial format (layers, basic entities, `Vec<EntityData>`) |
| v2 | Layer linetype/lineweight, `entity_styles` |
| v3 | Text and dimension entities |
| v4 | Layer/entity transparency, block definitions; `GeometryPayload` |
| v5 | Units, named views, layer states, point entity |
| v6 | Markups, text/leader/table styles, ellipse/leader/spline |
| v7 | Layouts/viewports, sheets, xrefs, table/hatch/image entities |
| v8 | Parameters and constraints |
| v9 | Text style `font_family` |
| v10 | Block attributes (ATTDEF/ATTRIB), associative dimension anchors, named dimension styles |
| v11 | PDF underlay pages, HATCH patterns/islands; frozen for 1.0 |

- Compatibility policy: the loader accepts v1–v11 and migrates step by step; saving always writes current v11; files newer than the supported version fail with `IoError::UnsupportedVersion` and ask the user to upgrade RustCAD. Future 1.x formats may only evolve via “new format version + single-step migration”. Changing field semantics or the postcard layout of `geometry.bin` requires a version bump; new geometry enum variants may only be appended at the end.
- Frozen contract tests: `crates/cad-io/tests/format_contract.rs`, `crates/cad-io/tests/fixtures/format/v1.rcad`–`v11.rcad`, `crates/cad-io/tests/snapshots/`.

### MCP tool interface (v1.0)

- Transport: Streamable HTTP, MCP endpoint `/mcp`, health check `GET /health` (returns `ok`, `service`, `version`, `toolset_version`, `transport`); every request requires `Authorization: Bearer <token>`.
- Frozen toolset (30 tools): `get_document_info`, `new_document`, `open_document`, `save_document`, `export_dxf`, `undo`, `redo`, `list_layers`, `create_layer`, `update_layer`, `delete_layer`, `list_entities`, `get_entity`, `create_line`, `create_polyline`, `create_rectangle`, `create_circle`, `create_arc`, `create_ellipse`, `create_point`, `create_text`, `create_spline`, `create_entities_batch`, `move_entities`, `copy_entities`, `rotate_entities`, `scale_entities`, `update_entity_style`, `delete_entities`, `clear_document`.
- Input schemas use MCP `inputSchema` (JSON Schema); names and parameter definitions are frozen in `crates/cad-mcp/contracts/tools_v1.json` and enforced by `cargo test -p cad-mcp`.
- Result convention: success returns JSON text, mutating tools include `"ok": true` plus result fields; failures are returned as MCP tool errors (`isError=true`) with a Chinese message, e.g. unknown tool is always `未知工具：<name>`.
- Versioning policy: `TOOLSET_VERSION = 1.0` is frozen; 1.x allows only backward-compatible additions (new tools or optional fields) with contract snapshot/doc updates; incompatible changes such as renaming/removing tools or changing required arguments/result shapes require a new major toolset version and documentation.
- Client configuration example:

```json
{
  "mcpServers": {
    "rustcad": {
      "type": "http",
      "url": "http://127.0.0.1:47921/mcp",
      "headers": {
        "Authorization": "Bearer <token>"
      }
    }
  }
}
```

## DXF Compatibility Matrix

> Regression fixtures live in `crates/cad-io/tests/fixtures/dxf/` and are verified by `cargo test -p cad-io --test dxf_compat`; `crates/cad-io/tests/dxf_features.rs` covers HATCH, DIMENSION, ELLIPSE/SPLINE/LEADER, IMAGE paths, nested/non-uniform INSERT, XREF, MLEADER/ACAD_TABLE, code pages, `$INSUNITS`/layer extras, OCS transforms and native R2000 export round-trips.

### Import Support

| Category | Supported | Simplified / Notes | Unsupported (skipped with warning) |
|---|---|---|---|
| Encoding & files | ASCII DXF (common R12–R2018 syntax), UTF-8; legacy code pages decoded per `$DWGCODEPAGE`: ANSI_936 (GBK), ANSI_950 (Big5), ANSI_932 (Shift-JIS), ANSI_949 (EUC-KR), Windows-125x | Single file limit 256 MiB; undeclared non-UTF-8 files fall back to GBK; undecodable bytes become replacement characters with a warning; `$INSUNITS` maps to the document length unit, `$LTSCALE` etc. are not applied | Binary DXF, DWG, encrypted/compressed archives |
| Basic geometry | `LINE`, `CIRCLE`, `ARC`, `POINT`, 2D `POLYLINE`, `LWPOLYLINE` | Bulge arc segments tessellated into polyline vertices (about 15° steps); per-entity arbitrary-axis OCS→WCS 2D projection, Z/elevation flattened | Mesh/polyface `POLYLINE`, `3DFACE`, `REGION` and other 3D solids |
| Curves | `ELLIPSE` (full ellipses stay `Ellipse`; partial ellipses become polylines), `SPLINE` (fit points preferred, otherwise NURBS sampling) | Partial ellipses sampled at about 5°; NURBS sampled points display as a spline | — |
| Text | `TEXT` (single line, uses second alignment point for `72/73` justification), `MTEXT` (plain text, `\P` newlines, `\U+XXXX` and `%%c/%%d/%%p` codes, attachment point converted to text center), `STYLE` table, `LEADER`-associated `MTEXT` merged back into `Leader.text` | `MTEXT` formatting control codes stripped; per-entity rotation/width not bound to entities; unknown SHX fonts map to empty or common CJK families | Extremely rare legacy files without `$DWGCODEPAGE` (GBK fallback) |
| Dimensions / leaders | `DIMENSION` (linear/rotated, aligned, 2-line angular, 3-point angular, radial, diameter, ordinate; reads `DIMSTYLE` DIMSCALE/DIMTXT/DIMASZ/DIMEXO/DIMEXE/DIMDEC), `LEADER`, `MLEADER` (common `CONTEXT_DATA`/`LEADER`/`LEADER_LINE` structure; multiple leaders split into Leader + text) | Rotated dimensions not horizontal/vertical/aligned become aligned with a warning; custom text overrides (group 1), DIMLFAC, tolerances/alternate units are not preserved; MLEADER extraction is best-effort and ignores arrow blocks/curved leader styles | Special/extended dimension types (e.g. arc-length dimensions skipped with warning) |
| Hatches | `HATCH` (polyline / edge boundaries including arcs, elliptic arcs, spline edges, bulges and OCS; built-in pattern library; island modes Normal/Outer/Ignore); `SOLID` kept as `SOLID` pattern and rendered as even-odd polygon fill on canvas/PDF/print | Unknown patterns fall back to parallel lines with a warning; pattern dashes and gradient fills are not preserved | Custom `.pat` files, gradient fills |
| Images | `IMAGE` + `IMAGEDEF`; relative paths resolved against the DXF directory to absolute paths; rotation/skew and fade→opacity; missing images can be relocated via "Relocate…" in the "External References & Image Paths" dialog | Clipping boundaries, brightness/contrast ignored; missing files keep the entity with a warning | Binary DXF embedded images, PDF/DWF/DGN underlays |
| Tables | `ACAD_TABLE` restored through its embedded anonymous display block (e.g. `*T1`) as a block reference | Display graphics only; not imported as editable table cells | Tables without an embedded display block |
| Blocks & attributes | `BLOCK`, nested `INSERT`, uniform/non-uniform scale (non-uniform baked), rotation, mirror, rectangular arrays, `ATTDEF`, `ATTRIB` | Arrays over 100×100 or 2000 instances truncated with a warning; nested depth limit 8; text/table/hatch approximated by average scale when baking non-uniform inserts | Missing block definitions, empty-tag attribute definitions |
| External references | XREF blocks load `.dxf` / `.rcad` by relative path, create a block definition and `XrefRecord`; missing or `.dwg` references create a red placeholder block with caption text and keep the record for "Rebind…" in the "External References & Image Paths" dialog; export writes native XREF blocks (flags=4 + path) with Preserve/Relative/Absolute path modes | Maximum recursion depth 4; block components flattened | DWG content parsing (placeholder + manual bind to `.dxf`/`.rcad` only) |
| Layers & styles | Layer name, ACI / true color (420), on/off, frozen (hidden), locked, transparency (440), common linetype names, lineweight (370); entity ACI/true color, linetype, lineweight, transparency (440); `STYLE` and `DIMSTYLE` tables saved into document styles | Unknown linetypes fall back to solid/by-layer with a warning; frozen layers treated as hidden | Custom linetype patterns, plot styles, annotation scales |
| Other | — | Invisible entities (group 60=1) are skipped with a summary warning; `$TEXTSTYLE`/`$DIMSTYLE` map to current styles; anonymous `*D` dimension blocks are not imported as block definitions | `VIEWPORT`, `OLE2FRAME`, `3DSOLID`, `SURFACE`, `MESH`, `WIPEOUT`, `POINTCLOUD`, `PROXY`, etc. are skipped/counted in warnings |

### Export Support (R2000 / AC1015 ASCII subset with complete table structure)

| Entity | Export form | Notes |
|---|---|---|
| `LINE` / `CIRCLE` / `ARC` / `LWPOLYLINE` / `POINT` / `TEXT` / `MTEXT` | Native R2000 entities | Single-line text writes `TEXT`; text containing newlines writes `MTEXT` (`\P` newlines, split into 3+1 groups above 200 chars); non-ASCII escaped as `\U+XXXX` |
| `ELLIPSE` / `SPLINE` | Native `ELLIPSE` / `SPLINE` | Splines written as fit-point splines; partial ellipses kept as polylines |
| `HATCH` | Native `HATCH` | Writes boundary/islands, pattern name, angle, spacing and pattern line definitions; `SOLID` writes a solid-fill (`70=1`) hatch |
| `DIMENSION` | Native `DIMENSION` + anonymous `*D` display block + `DIMSTYLE` table | Linear/aligned/3-point angular/radial/diameter/ordinate; entity styles matched to existing or synthesized `DIMSTYLE` entries with common default fields; arc-length dimensions still flattened |
| `BLOCK` references | Native `BLOCKS` + `INSERT` | Exports block definition components, `ATTDEF` definitions and `ATTRIB` values (including rotated/scaled/mirrored inserts); blocks referenced by `XrefRecord` are written as native XREF definitions (flags=4 + path) |
| `LEADER` | Native `LEADER` + associated `MTEXT` | Writes vertices and text height; arrow size preserved via matching/synthesized `DIMSTYLE` entries; text is emitted as associated `MTEXT` (re-imports as a separate text entity) |
| `IMAGE` (raster images) | Native `IMAGE` + `IMAGEDEF` / `ACAD_IMAGE_DICT` in `OBJECTS` | Writes insertion point, U/V vectors, pixel size (PNG/JPEG header probe, 1×1 fallback), fade→opacity; original path string preserved |
| `TABLE` / PDF underlays / arc-length dimensions | Expanded to `LINE` / `ARC` / `TEXT` | Tables and arc-length dimensions have no native output; PDF underlay page numbers cannot be preserved by standard IMAGE, outlines only |
| Tables | `HEADER` (with `$INSUNITS`/`$MEASUREMENT`/`$DWGCODEPAGE`/`$TEXTSTYLE`/`$DIMSTYLE`/dynamic `$HANDSEED`), `CLASSES`, `TABLES` (VPORT/LTYPE/LAYER/STYLE/VIEW/UCS/APPID/DIMSTYLE/BLOCK_RECORD with 330 owners, LAYER with 290 plot flag), `BLOCKS` (`*Model_Space`/`*Paper_Space`, user blocks, XREF blocks, anonymous `*D` dimension blocks), `ENTITIES`, `OBJECTS` (root dictionary + ACAD_GROUP + optional ACAD_IMAGE_DICT/IMAGEDEF) | Entities and block contents carry owner 330; layer/entity lineweight/transparency/true color; non-ASCII text, layer names, block names and style names escaped as `\U+XXXX`; native `DIMENSION` references its anonymous `*D` display block |

## Workspace Layout

| Path | Responsibility |
|---|---|
| `crates/cad-core` | Geometry primitives, entities/annotations/blocks/tables/hatches, document model, transactions/undo, spatial index, object snapping, constraint solver |
| `crates/cad-io` | Native `.rcad` read/write, manifest and version migration, DXF import (HATCH/DIMENSION/MLEADER/tables/blocks/XREF/code pages/OCS, etc.), full R2000 DXF export |
| `crates/cad-render` | wgpu line/grid/image rendering, scene snapshots, viewport culling, text layout cache, tessellation |
| `crates/cad-app` | eframe desktop app: UI, commands, document tabs, autosave, AI assistant, MCP process management, system resource monitor, printing/PDF |
| `crates/cad-mcp` | Standalone MCP service: Streamable HTTP `/mcp`, Bearer Token authentication, local GUI bridge, tool implementations |
| `packaging/windows` | Windows Inno Setup packaging configuration and assets |
| `packaging/linux` | Linux packaging scripts, RPM spec, desktop entry, icon, Dockerfile |
| `.github/workflows` | GitHub Actions build workflows (Linux / Windows / macOS) |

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

Tests cover geometry properties, transactions/undo, native project round-trips and migrations (v1–v11 historical fixtures), DXF import and size limits, tessellation/viewport culling, asynchronous PDF underlay rendering and error boundaries, AI tools, MCP contract snapshots, print preview/PDF, and system resource parsing. Large-drawing benchmarks live in `crates/cad-app/tests/large_drawing_perf.rs` (ignored by default; run manually in Release mode when needed):

```bash
cargo test --release -p cad-app --test large_drawing_perf -- --ignored --nocapture
```

The benchmarks include the 100k-entity pipeline, a 120k-entity feature scenario (block attributes, associative dimensions, HATCH patterns/islands, asynchronous PDF underlay rendering, save/load round-trip), and a long-running stability stress test. Release benchmark thresholds and reference results:

- 120k-entity scene build < 2s, PDF underlay background render < 10s, HATCH island expansion < 5s, `.rcad` save/load < 10s
- Long-running stress test (20 cycles of edit/undo-redo/scene/save-load): undo depth <= 200, process RSS growth < 256 MiB
- Latest Windows Release reference: 120,201-entity scene build ~21ms, save ~113ms, load ~83ms; long-running test RSS peak ~27 MiB
- Latest Linux (Rocky 9 WSL) Release reference: 120,201-entity scene build ~19ms, save ~99ms, load ~83ms; long-running test RSS stable across 20 cycles

## Logging & Diagnostics

- Logs are written to `%APPDATA%/RustCAD/logs/rustcad.log` (Linux: `~/.rustcad/logs/rustcad.log`), rotated to `rustcad.log.1` on startup when larger than 4 MiB; when running in a terminal they are also written to stderr, and `RUST_LOG` can override the log level.
- A panic hook records app version, OS, thread, location, panic payload and backtrace into the log file.
- The bottom of the Settings window provides an "Open Log Folder" button for diagnostics.
- PDF underlays render for the first time on a background thread; the Properties panel shows "rendering in background / render failed" status and the canvas refreshes automatically when ready. Limits: PDF files up to 256 MiB, raster images up to 16384×16384 with a 256 MiB decode budget; `.rcad` archive manifest/geometry entries have decompression limits; DXF import is limited to 256 MiB.
- Failures when opening/saving/autosaving, importing DXF, decoding PDF underlays/images, etc. are reported via status bar/toast and written to the log.

### macOS
Requires macOS 11+, Xcode Command Line Tools and Rust (`rustup target add aarch64-apple-darwin x86_64-apple-darwin`); run `packaging/macos/build.sh` to build the universal app bundle; see `packaging/macos/README.txt`. Settings and logs live in `~/.rustcad/` (`settings.ini`, `logs/rustcad.log`).

## Packaging & Release

- **Windows**: Compile `packaging/windows/rustcad.iss` with Inno Setup 6 to build the installer; the portable package consists of the release binaries and required runtime assets. Packaging outputs go to `dist/` and are not tracked by version control.
- **Linux**: Use `packaging/linux/build.sh` to produce the portable tarball, Debian package, and RPM package; AppImage generation is optional. Packaging configuration lives in `packaging/linux/`, and the Dockerfile and GitHub Actions workflow provide reproducible build environments.
- **macOS**: Use `packaging/macos/build.sh` to produce `RustCAD-<version>-macos-universal.zip` and `.dmg` (supporting x86_64 and arm64); use the GitHub Actions macOS runner when local macOS packaging is unavailable.
- **GitHub Actions**: `.github/workflows/linux-build.yml` produces Linux tar.gz / deb / rpm packages, `.github/workflows/windows-build.yml` produces the Windows installer exe and portable zip, and `.github/workflows/macos-build.yml` produces the macOS universal zip / dmg; pull requests only run format, Clippy and test checks, while pushes to `main`/`master` or manual dispatch build and upload artifacts.

## Development Conventions

- Keep geometry, document, and IO logic in `cad-core` / `cad-io`; the GUI and MCP reuse the same transaction APIs
- Long-running work (file import, network requests, PDF underlay rendering, print preview, PDF export, autosave, etc.) must not block the GUI main thread; these now run on background threads (manual save and MCP-confirmed save remain synchronous for reliable results)
- Keep formatting, clippy, and workspace tests green before committing

## Third-Party Assets

UI icons come from Tabler Icons (MIT) and Lucide (ISC); license files are located in `crates/cad-app/assets/icons/`.

## License

This project is licensed under the [Apache License, Version 2.0](LICENSE). Third-party icon assets are covered by their own licenses under `crates/cad-app/assets/icons/`.
