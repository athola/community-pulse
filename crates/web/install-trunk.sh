#!/bin/sh
# Installs a pinned Trunk release for x86-64 Linux into the given folder.
set -eu

version=v0.22.3
sha256=755255661b7742c87dcf7f966d71c5b0b36cc45ab937305f3a5d297c46f5e797

folder=$1
archive=$folder/trunk.tar.gz
mkdir -p "$folder"
curl -fsSL --retry 5 --retry-all-errors -o "$archive" \
    "https://github.com/trunk-rs/trunk/releases/download/$version/trunk-x86_64-unknown-linux-gnu.tar.gz"
echo "$sha256  $archive" | sha256sum --check
tar -xzf "$archive" -C "$folder"
