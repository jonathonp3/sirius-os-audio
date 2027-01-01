%global debug_package %{nil}

%global _bellatrix_source_version @BELLATRIX_VERSION@
%global _bellatrix_rpm_version %(echo %{_bellatrix_source_version} | tr '-' '.')

Name:           sirius-os-bellatrix
Version:        %{_bellatrix_rpm_version}
Release:        1%{?dist}
Summary:        Audio library manager for Sirius OS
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

Source0:        sirius-os-bellatrix-%{_bellatrix_source_version}.tar.gz
Source1:        sirius-os-bellatrix-%{_bellatrix_source_version}-vendor.tar.xz

%description
Bellatrix is the GTK4 and libadwaita music library manager for Sirius OS. It
provides search and sorting, multi-selection, tag editing, playlists,
duplicate detection, and a spectrum visualizer.

This package includes the Bellatrix application, the shared Sirius Audio
engine daemon, a launcher that starts the daemon when needed, desktop entry,
icons, AppStream metadata, license, and README.

%prep
%setup -q -n sirius-os-bellatrix-%{_bellatrix_source_version}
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
cargo build --release --locked --offline -p bellatrix -p sirius-audio-engine

%install
install -Dpm0755 sirius-os-audio/target/release/bellatrix \
  %{buildroot}%{_libexecdir}/sirius-audio-bellatrix/bellatrix
install -Dpm0755 sirius-os-audio/target/release/sirius-audio \
  %{buildroot}%{_libexecdir}/sirius-audio-bellatrix/sirius-audio
install -Dpm0755 sirius-os-audio/packaging/bellatrix-rpm-launcher.sh \
  %{buildroot}%{_bindir}/bellatrix

install -Dpm0644 sirius-os-audio/apps/bellatrix/packaging/org.siriusos.Bellatrix.desktop \
  %{buildroot}%{_datadir}/applications/org.siriusos.Bellatrix.desktop
install -Dpm0644 sirius-os-audio/apps/bellatrix/packaging/org.siriusos.Bellatrix.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/org.siriusos.Bellatrix.svg
install -Dpm0644 sirius-os-audio/apps/bellatrix/packaging/org.siriusos.Bellatrix.png \
  %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/org.siriusos.Bellatrix.png
install -Dpm0644 sirius-os-audio/apps/bellatrix/packaging/org.siriusos.Bellatrix.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/org.siriusos.Bellatrix.metainfo.xml

%post
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%postun
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%files
%{_bindir}/bellatrix
%{_libexecdir}/sirius-audio-bellatrix/bellatrix
%{_libexecdir}/sirius-audio-bellatrix/sirius-audio
%{_datadir}/applications/org.siriusos.Bellatrix.desktop
%{_datadir}/icons/hicolor/scalable/apps/org.siriusos.Bellatrix.svg
%{_datadir}/icons/hicolor/256x256/apps/org.siriusos.Bellatrix.png
%{_datadir}/metainfo/org.siriusos.Bellatrix.metainfo.xml
%license sirius-os-audio/LICENSE
%doc sirius-os-audio/README.md

%changelog
* Fri Jan 02 2027 Jonathon P <jonathon@sirius-os> - 0.2.24-1
- Add the headless MCP stdio server to the bundled shared engine and expose
  it through the AppImage wrapper for agent control of playback, queue,
  library search, likes, and playlists.

* Fri Jan 01 2027 Jonathon P <jonathon@sirius-os> - 0.2.23-1
- Ignore a normal daemon shutdown request while another Sirius Audio app is
  still connected, so quitting Rigel no longer disconnects Bellatrix.

* Fri Jan 01 2027 Jonathon P <jonathon@sirius-os> - 0.2.22-1
- Add smart Liked Songs with persistent star toggles and a pinned sidebar view.
- Use the Rhythmbox-style sortable table with album art, Year and Like columns
  in Library, Playlist and Queue; header sorting also reorders playlists and
  the queue.
- Use the GNOME system font at 11pt normal weight for track rows.

* Thu Dec 31 2026 Jonathon P <jonathon@sirius-os> - 0.2.21-1
- Add the initial COPR RPM for Bellatrix.
- Build with vendored Cargo dependencies for offline COPR builds.
- Include the shared audio-engine daemon and a launcher for it.
