#!/bin/sh
# Packs one built program with the plugin: pack.sh TARGET PROGRAM FOLDER
set -eu
target=$1 program=$2 out=$3
top=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/.claude-plugin" "$work/plugin/.claude-plugin" "$work/plugin/bin" "$work/plugin/hooks"
cp "$top/.claude-plugin/marketplace.json" "$work/.claude-plugin/"
cp "$top/plugin/.claude-plugin/plugin.json" "$work/plugin/.claude-plugin/"
cp "$top/plugin/README.md" "$work/plugin/"
cp -R "$top/plugin/types" "$work/plugin/"
for file in "$top"/plugin/hooks/*; do
    case $file in *.test.*) ;; *) cp "$file" "$work/plugin/hooks/" ;; esac
done
cp "$program" "$work/plugin/bin/"
chmod 755 "$work/plugin/bin/"*
case $target in
    *windows*)
        name=doom-$target.zip
        (cd "$work" && 7z a -tzip -bso0 "$out/$name" .claude-plugin plugin) ;;
    *)
        name=doom-$target.tar.gz
        # Without these, macOS adds things that only macOS understands.
        if tar --version | grep -q bsdtar; then plain="--no-xattrs --no-mac-metadata"; else plain=; fi
        # shellcheck disable=SC2086
        tar $plain -czf "$out/$name" -C "$work" .claude-plugin plugin ;;
esac
cd "$out"
if command -v sha256sum >/dev/null; then sha256sum "$name"; else shasum -a 256 "$name"; fi >"$name.sha256"
