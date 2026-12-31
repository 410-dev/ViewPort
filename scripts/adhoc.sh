#!/bin/bash
# iPhone·iPad 에 직접 설치하는 Ad Hoc IPA (등록한 기기 전용, 서명 유효기간 약 1년). 설명: docs/ios-install.md
# 사용법: scripts/adhoc.sh                       IPA 만들기 → dist/ViewPort-adhoc.ipa
#         scripts/adhoc.sh list                  등록된 기기
#         scripts/adhoc.sh add "이름" UDID       기기 등록 (종류별 연 100대. 지워도 그해에는 자리가 돌아오지 않는다)
#         scripts/adhoc.sh install [기기]        이 Mac 에 연결된 기기에 설치 (이름, UDID, Identifier)
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=dist/ViewPort-adhoc.ipa
. scripts/ios-common.sh

case "${1:-build}" in
list)
  "$ASC" GET '/v1/devices?limit=200' | python3 -c 'import json,sys
for d in json.load(sys.stdin)["data"]: a=d["attributes"]; print(a["udid"], a["status"], a["deviceClass"], a["name"])' ;;
add)
  [ $# -eq 3 ] || { echo '사용법: scripts/adhoc.sh add "이름" UDID'; exit 1; }
  "$ASC" POST /v1/devices "$(python3 -c 'import json,sys; print(json.dumps({"data":{"type":"devices","attributes":{"name":sys.argv[1],"udid":sys.argv[2],"platform":"IOS"}}}))' "$2" "$3")"
  echo "등록했습니다. scripts/adhoc.sh 로 IPA 를 다시 만들어야 이 기기에 설치됩니다." ;;
build)
  n=$("$ASC" GET '/v1/devices?limit=200&filter%5Bstatus%5D=ENABLED' | python3 -c 'import json,sys; print(len(json.load(sys.stdin)["data"]))')
  [ "$n" -gt 0 ] || { echo "등록된 기기가 없습니다. 먼저 scripts/adhoc.sh add 로 등록하세요."; exit 1; }
  build_ipa release-testing
  mkdir -p dist; cp "$IPA" "$OUT"
  echo "$OUT (빌드 번호 $BUILD, 기기 ${n}대용)" ;;
install)
  [ -f "$OUT" ] || { echo "$OUT 이 없습니다. 먼저 scripts/adhoc.sh 를 실행하세요."; exit 1; }
  dev=${2:-}
  if [ -z "$dev" ]; then
    xcrun devicectl list devices
    read -r -p "설치할 기기 이름 또는 Identifier: " dev
  fi
  xcrun devicectl device install app --device "$dev" "$OUT" ;;
*) sed -n '2,6p' "$0"; exit 1 ;;
esac
