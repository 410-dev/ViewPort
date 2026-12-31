# scripts/adhoc.sh, testflight.sh, testflight-refresh.sh 가 함께 쓰는 준비 과정 (직접 실행하지 않는다)
ENV_FILE=${APPLE_ENV_FILE:-$HOME/.config/appstoreconnect/env}
ASC=$(dirname "$ENV_FILE")/asc.py
BUNDLE_ID=dev.hysong.viewport
# TestFlight 에 마지막으로 올린 빌드의 보관본 (latest.xcarchive, latest.txt = 빌드 번호와 커밋)
RELEASE_DIR="$HOME/Library/Application Support/ViewPort-release"

[ -f "$ENV_FILE" ] || { echo "$ENV_FILE 이 없습니다. docs/ios-install.md 를 참고하세요."; exit 1; }
set -a; . "$ENV_FILE"; set +a
for v in APPLE_DEVELOPMENT_TEAM APPLE_API_ISSUER APPLE_API_KEY APPLE_API_KEY_PATH; do
  [ -n "${!v:-}" ] || { echo "$ENV_FILE 에 $v 가 없습니다."; exit 1; }
done
[ -f "$APPLE_API_KEY_PATH" ] || { echo "API 키 파일이 없습니다: $APPLE_API_KEY_PATH"; exit 1; }

# /usr/bin 을 맨 앞에: Xcode 는 IPA 를 만들 때 PATH 의 rsync 를 쓰는데 Homebrew 것으로는 "Copy failed" 로 실패한다
export PATH=/usr/bin:/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH

# 올릴 때마다 더 큰 번호가 필요하다: 20270101.1230 (UTC 날짜.시각)
new_build_number() { date -u +%Y%m%d.%H%M | sed 's/\.0*\([0-9]\)/.\1/'; }

# 추적 중인 아래 파일은 빌드하면서 바뀌므로 끝나고 되돌린다
TOUCHED=(src-tauri/gen/apple/viewport_iOS/Info.plist src-tauri/gen/apple/viewport.xcodeproj/project.pbxproj)
restore_touched() { local f; for f in "${TOUCHED[@]}"; do if [ -f "$f.bak" ]; then mv -f "$f.bak" "$f"; fi; done; }

build_ipa() { # export-method → IPA(결과 경로), BUILD(빌드 번호)
  [ -d node_modules ] || npm ci
  BUILD=$(new_build_number)
  local f; for f in "${TOUCHED[@]}"; do cp "$f" "$f.bak"; done; trap restore_touched EXIT
  rm -f src-tauri/gen/apple/build/arm64/*.ipa
  npm run tauri ios build -- --export-method "$1" --config "{\"bundle\":{\"iOS\":{\"bundleVersion\":\"$BUILD\"}}}"
  IPA=$(ls src-tauri/gen/apple/build/arm64/*.ipa | head -1)
}

upload_ipa() { # ipa
  API_PRIVATE_KEYS_DIR=$(dirname "$APPLE_API_KEY_PATH") \
    xcrun altool --upload-app --type ios --file "$1" --api-key "$APPLE_API_KEY" --api-issuer "$APPLE_API_ISSUER"
}

keep_archive() { # xcarchive, 빌드 번호, 커밋: 다음 갱신이 이 빌드를 다시 올린다
  mkdir -p "$RELEASE_DIR"
  rm -rf "$RELEASE_DIR/new.xcarchive"
  /usr/bin/ditto "$1" "$RELEASE_DIR/new.xcarchive"
  rm -rf "$RELEASE_DIR/latest.xcarchive"
  mv "$RELEASE_DIR/new.xcarchive" "$RELEASE_DIR/latest.xcarchive"
  echo "$2 $3" >"$RELEASE_DIR/latest.txt"
}

app_id() { "$ASC" GET "/v1/apps?filter%5BbundleId%5D=$BUNDLE_ID" | python3 -c 'import json,sys; d=json.load(sys.stdin)["data"]; print(d[0]["id"] if d else "")'; }
