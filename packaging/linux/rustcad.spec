%{!?rustcad_version:%global rustcad_version 0.8.0}
%{!?rustcad_bin_dir:%global rustcad_bin_dir %{_builddir}/rustcad-bin}
%{!?rustcad_source_dir:%global rustcad_source_dir .}

Name:           rustcad
Version:        %{rustcad_version}
Release:        1
Summary:        RustCAD lightweight 2D CAD desktop application
License:        Proprietary
BuildArch:      x86_64

Requires:       hicolor-icon-theme
Requires:       libX11
Requires:       libXi
Requires:       libXcursor
Requires:       libXrandr
Requires:       libxkbcommon
Requires:       libxkbcommon-x11
Requires:       libwayland-client
Requires:       libglvnd-glx
Requires:       libglvnd-egl
Requires:       vulkan-loader
Recommends:     mesa-vulkan-drivers
Recommends:     cups-client
Recommends:     google-noto-sans-cjk-ttc-fonts

%global debug_package %{nil}
%global __os_install_post %{nil}

%description
RustCAD is a lightweight 2D CAD desktop application written in Rust.
It supports drawing and editing, layers, dimensions, native .rcad projects,
DXF import/export, printing, PDF export, AI assistant and MCP integration.

%prep
# Prebuilt Rust binaries are supplied by packaging/linux/build.sh.

%build
# Prebuilt by cargo build --release before rpmbuild.

%install
rm -rf %{buildroot}
install -d %{buildroot}%{_bindir}
install -d %{buildroot}%{_libexecdir}/rustcad
install -d %{buildroot}%{_datadir}/applications
install -d %{buildroot}%{_datadir}/icons/hicolor/128x128/apps
install -d %{buildroot}%{_docdir}/rustcad

install -m 0755 %{rustcad_bin_dir}/cad-app %{buildroot}%{_libexecdir}/rustcad/RustCAD
install -m 0755 %{rustcad_bin_dir}/cad-mcp %{buildroot}%{_libexecdir}/rustcad/cad-mcp
install -m 0755 %{rustcad_source_dir}/packaging/linux/rustcad-launcher %{buildroot}%{_bindir}/rustcad
install -m 0644 %{rustcad_source_dir}/packaging/linux/rustcad.desktop %{buildroot}%{_datadir}/applications/rustcad.desktop
install -m 0644 %{rustcad_source_dir}/packaging/linux/rustcad.png %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/rustcad.png
install -m 0644 %{rustcad_source_dir}/README.md %{buildroot}%{_docdir}/rustcad/README.md
install -m 0644 %{rustcad_source_dir}/LICENSE %{buildroot}%{_docdir}/rustcad/LICENSE
install -m 0644 %{rustcad_source_dir}/demo.rcad %{buildroot}%{_docdir}/rustcad/demo.rcad
install -m 0644 %{rustcad_source_dir}/crates/cad-app/assets/icons/LICENSE-tabler %{buildroot}%{_docdir}/rustcad/LICENSE-tabler.txt
install -m 0644 %{rustcad_source_dir}/crates/cad-app/assets/icons/LICENSE-lucide %{buildroot}%{_docdir}/rustcad/LICENSE-lucide.txt

%files
%{_bindir}/rustcad
%{_libexecdir}/rustcad/RustCAD
%{_libexecdir}/rustcad/cad-mcp
%{_datadir}/applications/rustcad.desktop
%{_datadir}/icons/hicolor/128x128/apps/rustcad.png
%{_docdir}/rustcad/README.md
%{_docdir}/rustcad/LICENSE
%{_docdir}/rustcad/demo.rcad
%{_docdir}/rustcad/LICENSE-tabler.txt
%{_docdir}/rustcad/LICENSE-lucide.txt
