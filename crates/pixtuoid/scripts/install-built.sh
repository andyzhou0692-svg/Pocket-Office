#!/bin/sh
# Install already-built binaries only. Existing registrations use both hook names.
set -eu
if [ "$#" -ne 2 ]; then
    echo 'Usage: install-built.sh BUILD_DIR BIN_DIR' >&2
    exit 2
fi
src=$1
dest=$2
mkdir -p "$dest"
for name in pocket-office pocket-office-hook pixtuoid-hook; do
    if [ -d "$dest/$name" ]; then
        echo "Refusing to replace directory: $dest/$name" >&2
        exit 1
    fi
done
stage=$(mktemp -d "$dest/.pocket-office-install.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
trap 'exit 1' HUP INT TERM
install -m 755 "$src/pixtuoid" "$stage/pocket-office"
install -m 755 "$src/pixtuoid-hook" "$stage/pocket-office-hook"
ln "$stage/pocket-office-hook" "$stage/pixtuoid-hook"
# Rename instead of truncating an in-use executable or writing through an old symlink.
for name in pocket-office-hook pixtuoid-hook pocket-office; do
    mv -f "$stage/$name" "$dest/$name"
done
