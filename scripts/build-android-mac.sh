#!/bin/zsh
# Builds the release APK (aarch64) on the Mac build host (hoyounsong@m1max) from the clone at
# ~/tmp/viewport-build. With src-tauri/gen/android/keystore.properties Gradle signs it; without,
# the unsigned APK is aligned and signed with $VP_SIGN_KS (password $VP_SIGN_PASS), by default the
# Mac's standard Android debug key (~/.android/debug.keystore, SHA-256 186fa628…) that the installed
# app on the user's phone carries, so the build upgrades it in place.
# Result: ~/tmp/ViewPort.apk. Prints BUILD_OK at the end (ssh to that host always exits 0).
set -e
export PATH=$HOME/.cargo/bin:/opt/homebrew/bin:$PATH
export ANDROID_HOME=$HOME/Library/Android/sdk ANDROID_SDK_ROOT=$HOME/Library/Android/sdk
export NDK_HOME=${NDK_HOME:-$ANDROID_HOME/ndk/29.0.14206865}
export JAVA_HOME=${JAVA_HOME:-/Library/Java/JavaVirtualMachines/zulu-21.jdk/Contents/Home}
cd "${VP_SRC:-$HOME/tmp/viewport-build}"
[ -d node_modules ] && [ node_modules -nt package-lock.json ] || npm ci
npm run tauri android build -- --apk --target aarch64
BT=$ANDROID_HOME/build-tools/36.0.0
OUT=src-tauri/gen/android/app/build/outputs/apk/universal/release
if [ -f $OUT/app-universal-release.apk ]; then
  cp $OUT/app-universal-release.apk ~/tmp/ViewPort.apk
else
  $BT/zipalign -f -p 4 $OUT/app-universal-release-unsigned.apk ~/tmp/vp-aligned.apk
  $BT/apksigner sign --ks "${VP_SIGN_KS:-$HOME/.android/debug.keystore}" \
    --ks-pass "pass:${VP_SIGN_PASS:-android}" --key-pass "pass:${VP_SIGN_PASS:-android}" \
    --out ~/tmp/ViewPort.apk ~/tmp/vp-aligned.apk
fi
$BT/apksigner verify --print-certs ~/tmp/ViewPort.apk | grep -E 'DN|SHA-256'
echo BUILD_OK
