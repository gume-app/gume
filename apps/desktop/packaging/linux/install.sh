#!/bin/sh
# Installs Gume for the current user (no administrator rights), with a
# menu entry and .gume projects opening in it.
#   ./install.sh              install or update
#   ./install.sh --uninstall  remove (projects and settings stay)
set -eu

here=$(cd "$(dirname "$0")" && pwd)
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$data/gume-app"
entry="$data/applications/io.github.gumeapp.Gume.desktop"
mime="$data/mime/packages/gume.xml"

refresh() {
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$data/applications" || true
  command -v update-mime-database >/dev/null 2>&1 && update-mime-database "$data/mime" >/dev/null 2>&1 || true
}

if [ "${1:-}" = "--uninstall" ]; then
  rm -rf "$app"
  rm -f "$entry" "$mime"
  refresh
  echo "Gume was removed."
  exit 0
fi

if [ "$here" = "$app" ]; then
  echo "Run install.sh from the folder you unpacked." >&2
  exit 1
fi

mkdir -p "$data/applications" "$data/mime/packages"
rm -rf "$app.new"
cp -R "$here" "$app.new"
rm -rf "$app"
mv "$app.new" "$app"
sed "s|@DIR@|$app|g" "$here/io.github.gumeapp.Gume.desktop" > "$entry"
cp "$here/gume.xml" "$mime"
# The app's old name, which this takes the place of. Its data stays.
rm -rf "$data/opencut-app"
rm -f "$data/applications/app.opencut.OpenCut.desktop" "$data/mime/packages/opencut.xml"
refresh
echo "Gume is installed: look for it in the applications menu."
