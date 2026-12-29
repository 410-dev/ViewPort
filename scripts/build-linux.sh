#!/bin/bash
# Builds the x86_64 .deb and AppImage inside an Ubuntu 22.04 root of its own, so they run on
# distributions from 2022 on (a binary needs at least the glibc it was built with) and the
# build host needs nothing installed. Run as root on any x86_64 Linux:
#   build-linux.sh <source tree> <work dir>
# The root and caches stay in <work dir> for the next build (delete it to clean up; nothing
# is left mounted). Results: <work dir>/out. Prints BUILD_OK at the end.
set -euo pipefail
SRC=$(realpath "$1"); WORK=$(realpath -m "$2"); ROOT=$WORK/root
BASE=https://cdimage.ubuntu.com/ubuntu-base/releases/22.04/release
TAR=ubuntu-base-22.04.5-base-amd64.tar.gz
NODE=v22.22.1
mkdir -p "$ROOT" "$WORK/out"
if [ ! -f "$WORK/.ready" ]; then
  curl -fsS "$BASE/SHA256SUMS" -o "$WORK/SHA256SUMS"
  curl -fsS "$BASE/$TAR" -o "$WORK/$TAR"
  (cd "$WORK" && grep " \*$TAR\$" SHA256SUMS | sha256sum -c -)
  tar -xpf "$WORK/$TAR" -C "$ROOT" --numeric-owner && rm "$WORK/$TAR"
fi
cp -L /etc/resolv.conf "$ROOT/etc/resolv.conf"
mkdir -p "$ROOT/src"
rsync -a --delete --exclude /target --exclude /node_modules --exclude /.svelte-kit --exclude /build "$SRC"/ "$ROOT/src"/
cat > "$ROOT/build.sh" <<'IN'
set -euo pipefail
export HOME=/root DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8 PATH=/root/.cargo/bin:/opt/node/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
if [ ! -f /.ready ]; then
  apt-get update -q
  apt-get install -qy --no-install-recommends build-essential curl wget file ca-certificates git xz-utils pkg-config patchelf xdg-utils \
    libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libdbus-1-dev \
    libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-tools
  curl -fsS "https://nodejs.org/dist/$NODE/SHASUMS256.txt" -o /tmp/sums
  curl -fsS "https://nodejs.org/dist/$NODE/node-$NODE-linux-x64.tar.xz" -o "/tmp/node-$NODE-linux-x64.tar.xz"
  (cd /tmp && grep "node-$NODE-linux-x64.tar.xz\$" sums | sha256sum -c -)
  mkdir -p /opt/node && tar -xJf "/tmp/node-$NODE-linux-x64.tar.xz" -C /opt/node --strip-components=1
  curl -fsS https://sh.rustup.rs | sh -s -- -y --profile minimal
  rm -rf /tmp/* && apt-get clean && touch /.ready
fi
cd /src
npm ci
rm -rf target/release/bundle
# There is no FUSE in here: the bundling tools (AppImages themselves) unpack instead.
APPIMAGE_EXTRACT_AND_RUN=1 npm run tauri build -- --bundles deb,appimage
IN
# Mounts live in a namespace of their own and go with it.
NODE=$NODE unshare --mount --pid --fork --propagation private bash -c '
  mount -t proc proc "$0/proc" && mount --rbind /dev "$0/dev" && mount -t sysfs -o ro sysfs "$0/sys" && mount -t tmpfs tmpfs "$0/tmp"
  exec chroot "$0" /usr/bin/env -i NODE="$NODE" bash /build.sh' "$ROOT"
touch "$WORK/.ready"
rm -f "$WORK"/out/*
cp "$ROOT"/src/target/release/bundle/deb/*.deb "$ROOT"/src/target/release/bundle/appimage/*.AppImage "$WORK/out"/
(cd "$WORK/out" && sha256sum ./* && ls -la)
echo BUILD_OK
