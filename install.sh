#!/usr/bin/env bash
set -euo pipefail

echo "Building glass-assist (release, LTO)..."
cargo build --release

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.config/autostart"
install -m 755 target/release/glass-assist "$HOME/.local/bin/glass-assist"

cat > "$HOME/.local/share/applications/glass-assist.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Glass Assist
Comment=Lightweight Frosted White Assistive Ball for Linux
Exec=$HOME/.local/bin/glass-assist
Icon=emblem-default
Terminal=false
Categories=Utility;
StartupNotify=false
EOF

cat > "$HOME/.config/autostart/glass-assist.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Glass Assist
Comment=Lightweight Frosted White Assistive Ball for Linux
Exec=$HOME/.local/bin/glass-assist
Icon=emblem-default
Terminal=false
Categories=Utility;
StartupNotify=false
X-GNOME-Autostart-enabled=true
X-GNOME-Autostart-Delay=2
EOF

update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
echo "Installed to $HOME/.local/bin/glass-assist"
echo "Run: $HOME/.local/bin/glass-assist"
