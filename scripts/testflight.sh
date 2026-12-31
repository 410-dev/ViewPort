#!/bin/bash
# 지금 코드로 새 iOS 빌드를 만들어 TestFlight 에 올린다. 설명: docs/ios-install.md
# 사용법: scripts/testflight.sh [--no-upload]
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/ios-common.sh
[ "${1:-}" = --no-upload ] || [ -n "$(app_id)" ] || {
  echo "App Store Connect 에 $BUNDLE_ID 앱이 없습니다. 먼저 웹에서 만드세요 (docs/ios-install.md)."; exit 1; }

commit=$(git describe --always --dirty)
build_ipa app-store-connect
echo "빌드 완료: $IPA (빌드 번호 $BUILD, 커밋 $commit)"
[ "${1:-}" = --no-upload ] && exit 0

upload_ipa "$IPA"
keep_archive src-tauri/gen/apple/build/viewport_iOS.xcarchive "$BUILD" "$commit"
echo "업로드 완료. 처리가 끝나면(보통 몇 분에서 수십 분) TestFlight 에 나타납니다."
