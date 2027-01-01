%global debug_package %{nil}

%global _rigel_source_version @RIGEL_VERSION@
%global _rigel_rpm_version %(echo %{_rigel_source_version} | tr '-' '.')

Name:           sirius-os-rigel
Version:        %{_rigel_rpm_version}
Release:        1%{?dist}
Summary:        Music player for Sirius OS
License:        MIT
URL:            https://github.com/jonathonp3/sirius-os-audio
BuildArch:      x86_64

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  make
BuildRequires:  binutils
BuildRequires:  pkgconf-pkg-config
BuildRequires:  gtk4-devel
BuildRequires:  libadwaita-devel
BuildRequires:  alsa-lib-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  wayland-devel
BuildRequires:  libX11-devel
BuildRequires:  libXcursor-devel
BuildRequires:  libXi-devel
BuildRequires:  libXrandr-devel
BuildRequires:  mesa-libGL-devel

Requires:       gtk4
Requires:       libadwaita
Requires:       alsa-lib

Source0:        sirius-os-rigel-%{_rigel_source_version}.tar.gz
Source1:        sirius-os-rigel-%{_rigel_source_version}-vendor.tar.xz

%description
Rigel is the GTK4 and libadwaita music player for Sirius OS. It provides
transport controls, now playing, library browsing, playlists, MPRIS, and a
system tray.

This package includes the Rigel application, the shared Sirius Audio engine
daemon, a launcher that starts the daemon when needed, desktop entry, icons,
AppStream metadata, license, and README.

%prep
%setup -q -n sirius-os-rigel-%{_rigel_source_version}
cd sirius-os-audio
tar -xJf %{SOURCE1}
mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
cd sirius-os-audio
export CARGO_NET_OFFLINE=true
cargo build --release --locked --offline -p rigel -p sirius-audio-engine

%install
install -Dpm0755 sirius-os-audio/target/release/rigel \
  %{buildroot}%{_libexecdir}/sirius-audio-rigel/rigel
install -Dpm0755 sirius-os-audio/target/release/sirius-audio \
  %{buildroot}%{_libexecdir}/sirius-audio-rigel/sirius-audio
install -Dpm0755 sirius-os-audio/packaging/rigel-rpm-launcher.sh \
  %{buildroot}%{_bindir}/rigel

install -Dpm0644 sirius-os-audio/apps/rigel/packaging/org.siriusos.Rigel.desktop \
  %{buildroot}%{_datadir}/applications/org.siriusos.Rigel.desktop
install -Dpm0644 sirius-os-audio/apps/rigel/packaging/org.siriusos.Rigel.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/org.siriusos.Rigel.svg
install -Dpm0644 sirius-os-audio/apps/rigel/packaging/org.siriusos.Rigel.png \
  %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/org.siriusos.Rigel.png
install -Dpm0644 sirius-os-audio/apps/rigel/packaging/org.siriusos.Rigel.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/org.siriusos.Rigel.metainfo.xml

%post
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%postun
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%files
%{_bindir}/rigel
%{_libexecdir}/sirius-audio-rigel/rigel
%{_libexecdir}/sirius-audio-rigel/sirius-audio
%{_datadir}/applications/org.siriusos.Rigel.desktop
%{_datadir}/icons/hicolor/scalable/apps/org.siriusos.Rigel.svg
%{_datadir}/icons/hicolor/256x256/apps/org.siriusos.Rigel.png
%{_datadir}/metainfo/org.siriusos.Rigel.metainfo.xml
%license sirius-os-audio/LICENSE
%doc sirius-os-audio/README.md

%changelog
* Fri Jan 02 2027 Jonathon P <jonathon@sirius-os> - 0.1.58-1
- Add the headless MCP stdio server to the bundled shared engine and expose
  it through the AppImage wrapper for agent control of playback, queue,
  library search, likes, and playlists.

* Fri Jan 01 2027 Jonathon P <jonathon@sirius-os> - 0.1.57-1
- Add a persistent Like column to Rigel's track tables.
- Add a smart Liked Songs playlist with a header shortcut and a Playlists
  entry; like toggles update the smart view immediately.

* Fri Jan 01 2027 Jonathon P <jonathon@sirius-os> - 0.1.56-1
- Keep the shared audio daemon alive when another Sirius Audio client remains
  connected as Rigel quits.

* Fri Jan 01 2027 Jonathon P <jonathon@sirius-os> - 0.1.55-1
- Refresh the bundled shared audio engine with persistent per-track likes and
  the schema v2 migration used by Bellatrix's Liked Songs.

* Thu Jan 01 2027 Jonathon P <jonathon@sirius-os> - 0.1.54-1
- Replace two-line track rows with a sortable Title, Genre, Artist, Album and
  Time table; album sorting groups by disc and track number.
- Use the GNOME system font at 11pt normal weight for track rows.
- Reorder the real queue when Up next is sorted; keep library sort separate.

* Thu Jan 01 2027 Jonathon P <jonathon@sirius-os> - 0.1.53-1
- Normalize now-playing album art to a fixed 280×280 square, independent of
  source image resolution.
- Thin the transport dock and tighten the compact Rigel layout.

* Thu Dec 31 2026 Jonathon P <jonathon@sirius-os> - 0.1.52-1
- Add the initial COPR RPM for Rigel.
- Build with vendored Cargo dependencies for offline COPR builds.
- Include the shared audio-engine daemon and a launcher for it.
