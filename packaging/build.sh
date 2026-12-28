#!/bin/sh
# Makes the installer for Windows, also on Linux. It needs makensis (NSIS 3), cargo-about and curl.
#
#   packaging/build.sh FOLDER [VERSION]
#
# FOLDER is the one that the workflow "Windows" makes. VERSION is only for trying updates; it has
# to be the one of the program in FOLDER. The result is target/package/tracerforge-VERSION-setup.exe.
set -eu

folder=$(realpath "${1:?"usage: build.sh FOLDER [VERSION]"}")
root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/package"
version=${2:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/app/src-tauri/Cargo.toml" | head -n 1)}
mkdir -p "$out"

licenses="$folder/Licenses.txt"
echo "TracerForge is made with the libraries below. Each licence is followed by its text." > "$licenses"
for manifest in Cargo.toml app/src-tauri/Cargo.toml; do
    cargo about generate --manifest-path "$root/$manifest" --locked --fail --workspace \
        -c "$root/packaging/about.toml" "$root/packaging/about.hbs" -o "$out/part.txt"
    cat "$out/part.txt" >> "$licenses"
done
rm "$out/part.txt"

# Microsoft's small program that downloads WebView2. They let everyone pass it on.
webview="$out/webview.exe"
test -f "$webview" || curl -sSfLo "$webview" "https://go.microsoft.com/fwlink/p/?LinkId=2124703"

setup="$out/tracerforge-$version-setup.exe"
makensis -V2 -WX -DVERSION="$version" -DFOLDER="$folder" -DWEBVIEW="$webview" -DOUTFILE="$setup" \
    "$root/packaging/windows/tracerforge.nsi"
echo "$setup"
