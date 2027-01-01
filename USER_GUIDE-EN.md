# RustCAD User Guide

This guide is for users who use RustCAD for drafting, plotting, and AI/MCP workflows. For developer documentation, see [README-EN.md](README-EN.md).

中文版：[USER_GUIDE.md](USER_GUIDE.md).

> Applies to RustCAD 1.1.0.

## Feature Overview

- **Drawing & editing**: line, polyline, rectangle, circle, arc, ellipse, point, text, spline, block reference, image reference, hatch, table; move/copy/rotate/scale/mirror/offset/trim/extend/break/stretch/fillet/chamfer/array/explode/match properties/delete/undo-redo
- **Selection & aids**: pick/box select/select all, grip editing, object snap, grid snap, ortho, polar tracking, dynamic input, command history
- **Layers & properties**: left Layers panel (color/linetype/lineweight/transparency/visibility/lock), right Properties panel (geometry/style/multi-line text/table cell editing, block attribute values and definitions), text/dimension/leader/table style managers (`STYLE`/`DIMSTYLE`/`MLEADERSTYLE`/`TABLESTYLE`), parameters/constraint solving
- **Annotations**: linear/aligned/angular/radial/diameter/arc-length/ordinate/continue dimensions (associative dimensions created on endpoint/midpoint/center snaps or by picking circles/arcs update automatically when geometry changes; association can be removed in Properties), leader, revision cloud, hatch, table
- **Files & data**: native `.rcad` format, DXF import (HATCH/DIMENSION/ELLIPSE/SPLINE/LEADER/MLEADER/IMAGE/ACAD_TABLE, block definitions/nested INSERT/attributes/XREF, STYLE/DIMSTYLE, legacy code pages and OCS, etc.) and full R2000 export (native ELLIPSE/SPLINE/HATCH/DIMENSION, blocks/attributes/lineweight/transparency, complete table structure), recent files, multi-document tabs, autosave and recovery, close/exit confirmations
- **Printing & output**: print preview, native Windows system printing (printer/copies), Linux CUPS printing, PDF export (Chinese text to outlines, embedded images), multi-page layout PDF export, PNG export
- **UI & interaction**: multi-tab Ribbon, resizable left/right side panels, dark/light themes with multiple canvas presets, type-anywhere command entry, right-click menu, F2 command history, Space/Enter repeat last command, full shortcut set
- **AI assistant**: OpenAI-compatible Chat Completions + tool calls, streaming output, multiple model profiles and query, confirmation for sensitive actions, stop/unread indicators
- **MCP service**: GUI automatically starts/stops `cad-mcp`, Streamable HTTP + Bearer Token, real-time operations on the current canvas, 30 tools, port/token settings, conflict prompt and client config copy
- **System resource monitor**: dedicated right-side panel showing system and current-process CPU, memory, disk, handles, and uptime
- **Platforms**: Windows (installer/portable); Linux (tar.gz/deb/rpm, compatible with Debian 12+/Ubuntu 22.04+ and Rocky/RHEL 9 baselines; GUI runs on WSLg); macOS (universal Intel x86_64 + Apple Silicon arm64 app, macOS 11+)
- **Current limitations**: DXF import approximates unknown HATCH patterns with parallel lines; DIMENSION custom text overrides and DIMLFAC are not preserved; ACAD_TABLE is restored through its embedded display block (cells are not editable); MLEADER extracts common leader/text structures; mesh/polyface POLYLINE and 3D entities are skipped with warnings (see the "DXF Compatibility Matrix" in the README); intersection snaps and continue dimensions are not associated yet; hatch uses a built-in library of common line patterns (custom `.pat` files are not supported; SOLID fills render as polygon fills); encrypted/password-protected PDFs are not supported for underlays; on-canvas width factor only affects layout/centering (fully applied in PDF/printing) and oblique is approximated as italic; direct printing still fits model space to one page; manual save and MCP save run synchronously; Windows installers are not code-signed yet and may trigger SmartScreen; the macOS app is ad-hoc signed without Apple notarization and may require right-click Open on first launch; AppImage is optional and not produced by default.

## 1. Installation & Startup

### Windows
- Run `RustCAD-1.1.0-win64-setup.exe` and follow the wizard;
- Or extract `RustCAD-1.1.0-win64-portable.zip` and double-click `RustCAD.exe`;
- System fonts are used on first launch; the MCP service is disabled by default and can be enabled in Settings.

### Linux
- Debian/Ubuntu: `sudo apt install ./RustCAD-1.1.0-linux-amd64.deb`, then run `rustcad`; requires glibc ≥ 2.34 (Debian 12+ / Ubuntu 22.04+).
- Fedora/RHEL/Rocky: `sudo dnf install ./RustCAD-1.1.0-linux-x86_64.rpm`, then run `rustcad`.
- Portable tarball: extract `RustCAD-1.1.0-linux-x86_64.tar.gz` and run `./RustCAD` inside the directory (`cad-mcp` must be in the same directory).
- Linux printing requires CUPS with the `lp` command; installing `fonts-noto-cjk` is recommended for Chinese display.

### macOS
- Download and extract `RustCAD-1.1.0-macos-universal.zip`, or drag `RustCAD.app` from the `.dmg` into Applications; supports both Intel (x86_64) and Apple Silicon (arm64), requiring macOS 11+.
- The app is ad-hoc signed without Apple Developer signing/notarization. If macOS reports an unidentified developer on first launch, right-click `RustCAD.app` and choose Open, or run:
  `xattr -dr com.apple.quarantine /Applications/RustCAD.app`
- Settings and logs are stored in `~/.rustcad/`; printing uses the system `lp` (CUPS) command to print a temporary PDF.

- Upgrading from older versions: old `.rcad` files migrate automatically to v11 on open; back up important drawings first. Default settings and the MCP token are preserved.

## 2. Interface Overview

- **Title bar / Ribbon**: tabs for File, Home, Draw, Modify, Annotate, Insert, Parametric, View, Manage, Output, Collaborate, etc.; hover buttons to see command names and shortcuts.
- **Document tab bar**: below the Ribbon, shows all open drawings; a dot indicates unsaved changes; `+` creates a new tab; `×` closes a tab; unsaved changes trigger a confirmation.
- **Left "Layer Properties" panel**: create/delete layers, color/linetype/lineweight/visibility/lock, etc.; drag its right edge to resize.
- **Right panel**: switch via the vertical icon rail on the far right:
  - **Properties**: geometry/style of the current layer or selected objects, editable directly;
  - **AI Assistant**: ask questions at the bottom with OpenAI-compatible models;
  - **System Resources**: CPU, memory, disk, handles, etc. for the system and current RustCAD process (refreshed every 0.5 s).
  - Click the active icon to hide the panel and click again to reopen; drag the panel's left edge to resize.
- **Bottom command line**: shows the current command prompt and accepts commands/coordinates; command history count is shown on the right.
- **Bottom status bar**: snap/grid/ortho/polar toggle states, coordinates, zoom ratio, etc.

## 3. Drawing & Commands

### Direct Command Entry
No need to click the command line first: as long as focus is not in a text box and no dialog is open, just type letters to focus the command input automatically (AutoCAD-style).

Common commands (case-insensitive; type and press Enter):

| Command | Function |
|---|---|
| `L` / `LINE` | Line |
| `PL` / `PLINE` | Polyline |
| `REC` / `RECTANG` | Rectangle |
| `C` / `CIRCLE` | Circle |
| `A` / `ARC` | Arc |
| `EL` / `ELLIPSE` | Ellipse |
| `PO` / `POINT` | Point |
| `T` / `TEXT` / `MTEXT` | Text |
| `SPL` / `SPLINE` | Spline |
| `H` / `HATCH` | Hatch (automatic island detection) |
| `PDFATTACH` / `PDF` | Attach PDF underlay |
| `TABLE` / `TB` | Table |
| `M` / `MOVE` | Move |
| `CO` / `COPY` | Copy |
| `RO` / `ROTATE` | Rotate |
| `SC` / `SCALE` | Scale |
| `MI` / `MIRROR` | Mirror |
| `O` / `OFFSET` | Offset |
| `TR` / `TRIM` | Trim |
| `EX` / `EXTEND` | Extend |
| `F` / `FILLET` | Fillet |
| `CHA` / `CHAMFER` | Chamfer |
| `AR` / `ARRAY` | Array |
| `J` / `JOIN` | Join |
| `X` / `EXPLODE` | Explode |
| `MA` / `MATCHPROP` | Match properties |
| `B` / `BLOCK` | Create block |
| `I` / `INSERT` | Insert block |
| `DIM` / `DLI` | Linear dimension |
| `DAL` | Aligned dimension |
| `DAN` | Angular dimension |
| `DRA` | Radius dimension |
| `DDI` | Diameter dimension |
| `DIMARC` | Arc-length dimension |
| `DIMORDINATE` | Ordinate dimension |
| `DIMCONTINUE` | Continue dimension |
| `MLEADER` / `LEAD` | Leader |
| `STYLE` / `TEXTSTYLE` | Text style |
| `DIMSTYLE` / `DSTYLE` | Dimension style |
| `TABLESTYLE` | Table style |
| `MEASURE` / `DIST` | Measure |
| `U` / `UNDO`, `REDO` | Undo / Redo |
| `Z` / `ZOOM` / `ZE` | Zoom to fit |
| `SAVE`, `QSAVE` | Save |
| `OPEN` | Open project |
| `DXFIN` / `IMPORT` | Import DXF |
| `DXFOUT` / `EXPORT` | Export DXF |
| `OPTIONS` / `OP` | Global settings |
| `UNITS`, `PAGESETUP` | Drawing units / Page setup |
| `PRINT` / `PLOT` | Print preview |

### Coordinate Input
During a command, type directly in the command line or dynamic input box:
- `x,y`: absolute coordinates
- `@dx,dy`: coordinates relative to the previous point
- `distance<angle`: polar coordinates
- Single value: length, radius, angle, or scale factor (depends on the current prompt)
- Full-width Chinese punctuation is normalized automatically (e.g. `，`, `＠`, `．`)

### Drawing & Editing
- Drawing tools are on the Draw Ribbon or the left vertical toolbar; pick a tool and click/type on the canvas to finish.
- Selection: click to pick; Shift/Ctrl-click to add; drag in empty space left-to-right for window selection, right-to-left for crossing selection.
- Grip editing: drag blue grips of selected objects; Esc cancels the current operation.
- Right-click on canvas: context menu with finish/cancel command, cut/copy/paste/delete, select all, zoom fit, repeat last command.
- Enter or Space: repeats the last command when idle; finishes commands like Polyline/Spline/Leader.
- F2: open/close the command history window (history can be cleared).
- Select all `Ctrl+A`, delete `Delete`, undo `Ctrl+Z`, redo `Ctrl+Y`.

### Layers & Object Properties
- Left Layer Properties: create layer, delete current layer (layer 0 or layers still containing entities cannot be deleted), switch current layer, show/hide, lock/unlock, change color/linetype/lineweight.
- With one object selected, the right Properties panel edits color, layer, linetype, lineweight, transparency, etc.; text, leader, table and hatch have their own editors. Hatch supports angle/spacing/double lines plus basic pattern presets such as ANSI31 diagonal, ANSI37 cross, horizontal, vertical, grid and dense fill.
- Text content supports multi-line editing (type newlines in the Content field in the Properties panel; `Ctrl+Enter` or clicking elsewhere commits, `Esc` cancels).
- Table: select a table and click "Edit Table…" to change rows/columns, row height/column width, text height, rotation and each cell; use "+Row/-Row/+Column/-Column" to add or remove rows/columns quickly, and existing cell contents are preserved when resizing.

## 4. Files, Multi-Document & Autosave

- **New tab**: `Ctrl+N` or File → New Tab; each tab has an independent document, undo history, camera and selection.
- **Open project**: `Ctrl+O` or File → Open Project opens `.rcad` in a new tab; File → Recent Files lists the latest 8 projects.
- **Save / Save As**: `Ctrl+S` saves, `Ctrl+Shift+S` saves as.
- **Switch tabs**: click a tab title, or `Ctrl+Tab` to cycle.
- **Close tab**: click `×` on the tab; unsaved changes prompt "Save and Close / Don't Save / Cancel".
- **Exit**: unsaved changes prompt; "Save and Exit" saves the current tab and other named dirty tabs; unnamed dirty tabs block exit and prompt you to save or close them first.
- **Autosave and recovery**: Settings → Behavior → Autosave configures interval and mode:
  - Fixed folder: periodically writes separate named recovery copies without touching source files;
  - Overwrite source: for named drawings saves directly to the source file; untitled drawings go to the recovery folder.
  - On startup, recovery copies can be restored one by one or ignored and deleted.

### DXF Import / Export
- File → Import DXF… or `DXFIN`: runs on a background thread with a progress window so the UI stays responsive; after import an "DXF Import Notes" dialog lists unsupported/simplified items.
- Supported: LINE, CIRCLE, ARC, LWPOLYLINE (with bulge tessellation and OCS), POLYLINE, POINT, TEXT, MTEXT (including `\U+XXXX` / `%%c` codes), ELLIPSE, SPLINE, LEADER, MLEADER (common structures); DIMENSION (linear/aligned/angular/radial/diameter/ordinate, kept as dimension entities and reading DIMSTYLE); HATCH (built-in pattern library and islands; SOLID fills render as polygon fills on canvas/PDF/print); IMAGE + IMAGEDEF (relative path resolution, missing files reported); ACAD_TABLE (restored via embedded display block); block definitions/nested INSERT/non-uniform INSERT (baked into geometry)/ATTDEF/ATTRIB; XREF (loads `.dxf` / `.rcad` by relative path; missing or `.dwg` references show a red placeholder block and can be rebound with "Rebind…" in the External References dialog); text/dimension style tables saved into the document; legacy `$DWGCODEPAGE` decoding (GBK/Big5/Shift-JIS, etc.), `$INSUNITS`, frozen/locked layers, transparency and true color.
- Mesh/polyface POLYLINE, 3D solids, unknown HATCH patterns, ACAD_TABLE without a display block, etc. are skipped or simplified and listed in the import notes dialog.
- See the "DXF Compatibility Matrix" in the project README for the full import/export matrix and regression fixtures; export is an R2000 (AC1015) ASCII subset with the complete table structure (VPORT/LTYPE/LAYER/STYLE/VIEW/UCS/APPID/DIMSTYLE/BLOCK_RECORD/OBJECTS) and native ELLIPSE/SPLINE/HATCH/DIMENSION plus block definitions/INSERT/ATTDEF/ATTRIB, lineweight, transparency and true color; multi-line text is written as native MTEXT, leaders as native LEADER + associated MTEXT, and raster images as native IMAGE + IMAGEDEF; tables, PDF underlays and arc-length dimensions are still expanded to basic primitives.
- File → Export DXF… or `DXFOUT`: exports a R2000 ASCII DXF readable by other CAD tools (non-ASCII text, layer names, block names and style names are written as `\U+XXXX` escapes); multi-line text is written as native `MTEXT`, leaders as native `LEADER` + associated `MTEXT`, and raster images as native `IMAGE` + `IMAGEDEF`; external references are written as native XREF blocks (relative paths are used when exporting to a file); dimensions are written as native `DIMENSION` with anonymous `*D` display blocks; entities/table entries carry owner handles and a dynamic `$HANDSEED`.
- External References & Image Paths (`XREF` / `XR`): one dialog lists both external references and document image references; missing/unsupported references show a red placeholder block and can be fixed via "Rebind…"/"Relocate…" (updates all matching references); the image list includes images inside block definitions and shows missing counts.

### Image References
- Insert → Attach Image (`IMAGEATTACH`) inserts PNG/JPEG references; position, size, rotation and opacity are adjustable.

## 5. Printing & PDF

- **Print preview**: `Ctrl+P` or File → Print Preview…; toggle landscape/portrait; the preview bitmap is built on a background thread and cached as a texture, so large drawings do not block the UI. PDF export, multi-page layout PDF and batch publishing also run in the background with status feedback; partial batch failures open a result window listing failed files.
- **System printing**:
  - Windows: File → Print…, the Home toolbar "Print", or "Print…" in the preview window opens the system print dialog; choose printer and copies, then print (vector GDI output with Chinese support).
  - Linux: currently prints a temporary PDF through the system `lp` (CUPS); make sure CUPS is installed and configured.
- **Export PDF**: "Export PDF…" in the preview window exports a single model-space page; "Export all layouts as multi-page PDF…" emits one page per layout, mapping and clipping each viewport by its configured scale; Output → Publish PDF automatically emits all layouts when layouts exist. Chinese text is emitted as vector outlines (no `?`), and raster image references are embedded.
- **Text styles**: configure font family, height, width factor and oblique angle in the style manager (`STYLE`); PDF/printing fully apply width factor and oblique angle, while the canvas applies font family with an italic approximation.
- Direct model-space printing fits to a single page; adjust paper, orientation and margins in "Page Setup…" or Settings → Print.

## 6. Global Settings

Entry: File → Settings… (no default Ctrl+, shortcut; use the File menu). Settings are saved to:
- Windows: `%APPDATA%\RustCAD\settings.ini`
- Linux: `~/.rustcad/settings.ini` (or `$APPDATA/RustCAD/settings.ini`)

Pages:
- **Appearance**: theme (dark/light/system), accent color, density, corner radius, UI scale, font size, animations, tooltip delay, Ribbon icon size, sidebar visibility.
- **Canvas**: background presets (charcoal, dark blue, light, etc.), coordinate HUD, axes, zoom buttons, crosshair, pickbox size, grips/snap markers/measure overlay.
- **Drafting Aids**: grid, object snap types, polar angle, grid snap, dynamic input, snap tolerance.
- **Print**: default paper, orientation, margins.
- **Behavior**: command history limit, autosave toggle/interval/mode/recovery folder, toast notifications, backup on save, wheel zoom direction/strength.
- **AI Assistant**: manage multiple OpenAI-compatible models (Base URL / API Key / model name), query available models and choose the active model.
- **MCP Service**: enable/disable MCP service, port, Bearer Token, endpoint/Header/client config copy, reset Token, status.
- **Credential security**: the MCP token and AI API keys are no longer written in plaintext to `settings.ini`. They are stored in the OS secure store (Windows Credential Manager / macOS Keychain / Linux Secret Service, falling back to a restricted `~/.rustcad/credentials.json` when Secret Service is unavailable). Plaintext credentials from older `settings.ini` files are migrated and removed on first launch. `settings.ini` is written atomically (0600 on Unix), and the GUI passes the token to `cad-mcp` over an inherited pipe so it never appears in process command-line arguments.

## 7. AI Assistant

- Click the AI icon on the right rail (or press `Ctrl+Shift+A`); choose a model at the bottom and enter a natural-language request.
- Supports OpenAI-compatible Chat Completions + tool-call APIs; add multiple model profiles in Settings → AI Assistant and query `/models`.
- The AI uses tools to read drawing summaries and create/modify/delete entities and layers; deleting entities/layers or clearing the drawing requires clicking "Allow" in a confirmation card.
- Click stop to cancel while running; "Task completed" and error messages appear in the conversation; if the panel is hidden, a blue unread dot appears on the AI icon when finished.

## 8. MCP Service (AI Client Integration)

1. Open RustCAD → File → Settings → MCP Service;
2. Check "Enable MCP Service": RustCAD automatically starts `cad-mcp.exe` (Windows) or `cad-mcp` (Linux) from the same directory in the background, and stops it on exit;
3. Default endpoint: `http://127.0.0.1:47921/mcp`, header: `Authorization: Bearer <Token>`;
4. You can edit the port, copy the token, or click "Reset Token" to generate a new one; closing the settings window restarts the service with the new configuration, so update the client configuration accordingly;
5. The settings page provides one-click copy of a sample MCP client JSON configuration.

Notes:
- MCP tool calls operate on the live document in the current RustCAD window and repaint immediately; changes share the same undo/redo history;
- If the port is occupied or the service fails to start, a dialog appears with "Open MCP Settings", "Retry" and "Close";
- MCP toolset interface version v1.0 is frozen (30 tools); `/health` returns `toolset_version`; tool names, arguments and success JSON fields remain backward compatible within 1.x;
- Tool failures are returned to AI clients as error text (for example `未知工具：xxx`); native project format v11 is frozen, older `.rcad` files migrate automatically, and files newer than the supported version prompt the user to upgrade RustCAD;
- Restart the AI client or reconnect MCP after first use or after resetting the token.

## 9. System Resources Panel

Click the pulse icon on the far-right icon rail to view:
- **System resources**: CPU usage and logical cores, physical memory, commit memory, system disk usage (progress bars turn warning color at ≥85%);
- **Current RustCAD process**: CPU usage (share of total system capacity), working set/private memory/peak working set, handle count, uptime;
- Refreshed about every 0.5 s and stops when the panel is hidden; Windows uses native APIs, Linux reads `/proc` and `statvfs`.

## 10. Shortcut Reference

| Shortcut | Function |
|---|---|
| `Ctrl+N` | New tab |
| `Ctrl+O` | Open project (new tab) |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / Save As |
| `Ctrl+P` | Print preview |
| `Ctrl+Z` / `Ctrl+Y` (or `Ctrl+Shift+Z`) | Undo / Redo |
| `Ctrl+X` / `Ctrl+C` / `Ctrl+V` | Cut / Copy / Paste |
| `Ctrl+A` | Select all entities |
| `Ctrl+Tab` | Switch to next tab |
| `Ctrl+Shift+A` | Show/hide AI Assistant |
| `Delete` | Delete selected objects |
| `Esc` | Cancel current command / clear selection |
| `Enter` / Space | Confirm; repeat last command when idle |
| `F2` | Command history window |
| `F3` | Object snap toggle |
| `F7` / `F8` / `F9` / `F10` | Grid / Ortho / Grid snap / Polar tracking |
| `F11` / `F12` | Fullscreen / Dynamic input toggle |
| Right mouse button | Canvas context menu |

## 11. FAQ

- **Large DXF import is slow / UI looks stuck**: use the Release build; import runs on a background thread with a progress window. Debug builds parse slower but do not freeze the UI.
- **MCP connection failed (ECONNREFUSED)**: ensure MCP Service is enabled and the port/token match the client configuration; if a port conflict dialog appears, change the port in Settings or close the process using it and retry.
- **Nothing prints**: ensure a printer driver is installed (Windows) or CUPS + `lp` (Linux); check the page range in print preview first.
- **Chinese shows as boxes / missing in PDF**: install Chinese system fonts (e.g. `fonts-noto-cjk`); PDF Chinese text is converted to outlines using system fonts.
- **A DXF import notes dialog appears**: some entities (such as invisible entities, mesh POLYLINEs, unknown HATCH patterns, ACAD_TABLE without a display block, missing images/external references) were skipped or simplified; missing external references show a red placeholder block that can be rebound, and missing images can be relocated, from the "External References & Image Paths" dialog.
- **How to clean recovery files**: choose ignore-and-delete in the startup recovery dialog, or restore each file and save it under a new name.
- **PDF underlay shows "rendering in background" or "render failed"**: the first open renders the PDF page on a background thread and refreshes the canvas when done; if it fails, check whether the file is corrupt/encrypted or the page number is valid.
- **Logs and crash diagnostics**: logs are stored at `%APPDATA%/RustCAD/logs/rustcad.log` (Linux: `~/.rustcad/logs/rustcad.log`); click "Open Log Folder" at the bottom of File → Settings. On crash, version, location and backtrace are appended to the log.

## License

This project is licensed under the [Apache License 2.0](LICENSE).
