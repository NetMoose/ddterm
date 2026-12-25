#!/bin/sh
set -eu

release_dir=${CARGO_TARGET_DIR:-target}/release
vte_package=libvte-2.91-gtk4-0
vte_library=libvte-2.91-gtk4.so.0
vte_libdir=$(pkg-config --variable=libdir vte-2.91-gtk4)
vte_version=$(dpkg-query -W -f='${source:Version}' "$vte_package")
icu_package=libicu74
icu_version=$(dpkg-query -W -f='${source:Version}' "$icu_package")

# Search the bundle for indirect dependencies too: VTE needs ICU, which needs ICU data.
cargo rustc --release --locked --bin ddterm -- -C 'link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib'

bundle=$(mktemp -d)
trap 'rm -rf "$bundle"' EXIT
install -Dm755 "$release_dir/ddterm" "$bundle/ddterm"
install -Dm644 "$vte_libdir/$vte_library" "$bundle/lib/$vte_library"
install -m644 "$vte_libdir/libicuuc.so.74" "$vte_libdir/libicudata.so.74" "$bundle/lib/"
install -Dm644 "/usr/share/doc/$vte_package/copyright" "$bundle/licenses/VTE-copyright"
install -m644 "/usr/share/doc/$icu_package/copyright" "$bundle/licenses/ICU-copyright"
install -m644 /usr/share/common-licenses/GPL-3 /usr/share/common-licenses/LGPL-3 "$bundle/licenses/"
printf 'Ubuntu source package vte2.91 %s\nhttps://launchpad.net/ubuntu/+source/vte2.91/%s\n' \
    "$vte_version" "$vte_version" > "$bundle/licenses/VTE-source.txt"
printf 'Ubuntu source package icu %s\nhttps://launchpad.net/ubuntu/+source/icu/%s\n' \
    "$icu_version" "$icu_version" > "$bundle/licenses/ICU-source.txt"

banner=$("$bundle/ddterm" --version)
version=${banner#ddterm }
if [ "$banner" != "ddterm $version" ] ||
    [ "$version" != "${version%%[[:space:]]*}" ] ||
    ! printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$'; then
    echo "Unexpected ddterm --version output: $banner" >&2
    exit 1
fi
printf '%s\n' "$version" > "$bundle/VERSION"
archive=${1:-"$release_dir/ddterm-$version-linux-amd64.tar.gz"}
install -d "$bundle/locales"
install -m644 locales/*.ftl "$bundle/locales/"
tar -czf "$archive" -C "$bundle" ddterm VERSION lib licenses locales
printf '%s\n' "$archive"
