#!/bin/sh
set -eu

release_dir=${CARGO_TARGET_DIR:-target}/release
archive=${1:-"$release_dir/ddterm-linux-amd64.tar.gz"}
vte_package=libvte-2.91-gtk4-0
vte_library=libvte-2.91-gtk4.so.0
vte_libdir=$(pkg-config --variable=libdir vte-2.91-gtk4)
vte_version=$(dpkg-query -W -f='${source:Version}' "$vte_package")

cargo rustc --release --locked --bin ddterm -- -C 'link-arg=-Wl,-rpath,$ORIGIN/lib'

bundle=$(mktemp -d)
trap 'rm -rf "$bundle"' EXIT
install -Dm755 "$release_dir/ddterm" "$bundle/ddterm"
install -Dm644 "$vte_libdir/$vte_library" "$bundle/lib/$vte_library"
install -Dm644 "/usr/share/doc/$vte_package/copyright" "$bundle/licenses/VTE-copyright"
install -m644 /usr/share/common-licenses/GPL-3 /usr/share/common-licenses/LGPL-3 "$bundle/licenses/"
printf 'Ubuntu source package vte2.91 %s\nhttps://launchpad.net/ubuntu/+source/vte2.91/%s\n' \
    "$vte_version" "$vte_version" > "$bundle/licenses/VTE-source.txt"

tar -czf "$archive" -C "$bundle" ddterm lib licenses
