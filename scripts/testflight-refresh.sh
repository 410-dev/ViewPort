#!/bin/bash
# TestFlight 빌드는 90일 뒤 만료된다. 최근 업로드가 60일을 넘으면 마지막으로 올린 빌드를 빌드 번호만 바꿔
# 다시 올린다 (다시 컴파일하지 않으므로 앱 내용은 같다). 새 버전을 올리면 그때부터 60일을 다시 센다.
# launchd 가 매일 실행한다. Mac 이 꺼져 있던 날은 건너뛰고 다음에 따라잡는다.
#
# 사용법: scripts/testflight-refresh.sh              필요할 때만 올림
#         scripts/testflight-refresh.sh --force      바로 올림
#         scripts/testflight-refresh.sh --dry-run [xcarchive]  올리지 않고 IPA 만 만들어 본다
#         scripts/testflight-refresh.sh --install    예약 등록
#         scripts/testflight-refresh.sh --uninstall  예약 해제
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
LABEL=dev.hysong.viewport.testflight
AGENT=$HOME/Library/LaunchAgents/$LABEL.plist
LOG=$HOME/Library/Logs/ViewPort-testflight.log
MAX_AGE_DAYS=60
MODE=${1:-}

case "$MODE" in
--install)
  mkdir -p "$(dirname "$AGENT")"
  cat >"$AGENT" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key><array><string>/bin/bash</string><string>$REPO/scripts/testflight-refresh.sh</string></array>
  <key>StartCalendarInterval</key><dict><key>Hour</key><integer>15</integer><key>Minute</key><integer>23</integer></dict>
  <key>StandardOutPath</key><string>$LOG</string>
  <key>StandardErrorPath</key><string>$LOG</string>
</dict></plist>
P
  launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
  launchctl bootstrap "gui/$(id -u)" "$AGENT"
  echo "매일 15:23 에 확인합니다. 기록: $LOG"; exit ;;
--uninstall)
  launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
  rm -f "$AGENT"; echo "예약을 해제했습니다."; exit ;;
"" | --force | --dry-run) ;;
*) sed -n '6,11p' "$0"; exit 1 ;;
esac

notify() { osascript -e 'on run a' -e 'display notification (item 2 of a) with title (item 1 of a) sound name "Basso"' -e 'end run' "$1" "$2" >/dev/null 2>&1 || true; }
T=$(mktemp -d)
finish() {
  local code=$?
  rm -rf "$T"
  if [ $code -ne 0 ] && [ "$MODE" != --dry-run ]; then
    notify "ViewPort TestFlight 갱신 실패" "내일 다시 시도합니다. 기록: ~/Library/Logs/ViewPort-testflight.log"
  fi
}
trap finish EXIT

cd "$REPO"
. scripts/ios-common.sh
echo "=== $(date '+%F %T')"

SRC=$RELEASE_DIR/latest.xcarchive
commit=dry-run
if [ "$MODE" = --dry-run ]; then
  SRC=${2:-$SRC}
else
  [ -d "$SRC" ] || { echo "아직 올린 빌드가 없습니다. 첫 빌드는 scripts/testflight.sh 로 올립니다."; exit 0; }
  read -r kept commit <"$RELEASE_DIR/latest.txt"
  app=$(app_id)
  [ -n "$app" ] || { echo "App Store Connect 에서 $BUNDLE_ID 앱을 찾지 못했습니다."; exit 1; }
  last=$("$ASC" GET "/v1/builds?filter%5Bapp%5D=$app&sort=-uploadedDate&limit=1" | python3 -c 'import json,sys,datetime as d
b=json.load(sys.stdin)["data"]
a=b[0]["attributes"] if b else None
print((d.datetime.now(d.timezone.utc)-d.datetime.fromisoformat(a["uploadedDate"])).days if a else 0, a["version"] if a else "-")')
  read -r age live <<<"$last"
  [ "$live" != - ] || echo "TestFlight 에 아직 빌드가 보이지 않습니다 (처리 중)."
  echo "최근 업로드: ${age}일 전, 빌드 $live (보관본 $kept, 커밋 $commit)"
  if [ "$MODE" != --force ] && [ "$age" -lt "$MAX_AGE_DAYS" ]; then echo "아직 올릴 필요가 없습니다."; exit 0; fi
  # 다른 곳에서 더 새 빌드를 올렸다면 옛 코드로 덮지 않는다
  if [ "$live" != - ] && [ "$live" != "$kept" ]; then
    echo "TestFlight 의 최신 빌드($live)가 이 Mac 의 보관본($kept)과 다릅니다. scripts/testflight.sh 로 새로 올리세요."; exit 1
  fi
fi

BUILD=$(new_build_number)
/usr/bin/ditto "$SRC" "$T/a.xcarchive"
plist=$(ls -d "$T"/a.xcarchive/Products/Applications/*.app)/Info.plist
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $BUILD" "$plist"
/usr/libexec/PlistBuddy -c "Set :ApplicationProperties:CFBundleVersion $BUILD" "$T/a.xcarchive/Info.plist"
cat >"$T/options.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>export</string>
  <key>signingStyle</key><string>automatic</string>
  <key>teamID</key><string>$APPLE_DEVELOPMENT_TEAM</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
</dict></plist>
P
xcodebuild -exportArchive -archivePath "$T/a.xcarchive" -exportPath "$T/out" -exportOptionsPlist "$T/options.plist" \
  -allowProvisioningUpdates -authenticationKeyPath "$APPLE_API_KEY_PATH" \
  -authenticationKeyID "$APPLE_API_KEY" -authenticationKeyIssuerID "$APPLE_API_ISSUER"
ipa=$(ls "$T"/out/*.ipa | head -1)
if [ "$MODE" = --dry-run ]; then
  mkdir -p dist; cp "$ipa" dist/ViewPort-refresh-test.ipa
  echo "올리지 않음: dist/ViewPort-refresh-test.ipa (빌드 번호 $BUILD)"; exit 0
fi

upload_ipa "$ipa"
keep_archive "$T/a.xcarchive" "$BUILD" "$commit"
echo "빌드 $BUILD 업로드 완료"
notify "ViewPort" "TestFlight 빌드를 갱신했습니다 ($BUILD)."
