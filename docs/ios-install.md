# iPhone·iPad 에 설치하기

| | Ad Hoc | TestFlight (내부 테스트) |
|---|---|---|
| 설치 | Mac 에 연결해서 | 기기의 TestFlight 앱에서 |
| 대상 | UDID 를 등록한 기기 | 초대한 내부 테스터의 기기 (UDID 필요 없음) |
| 유효기간 | 약 1년 | 빌드마다 90일 (60일마다 자동으로 다시 올림) |

번들 ID 가 같아 한 기기에서 서로 덮어쓴다.

서명 정보는 `~/.config/appstoreconnect/env` 의 App Store Connect API 키를 쓴다(MediaHoarder 와 공용). 앱 ID, 인증서,
프로비저닝 프로파일은 Xcode 가 자동으로 만든다.

# Ad Hoc

## 1. 기기 등록 (기기마다 한 번)

```bash
scripts/adhoc.sh list                  # 이미 등록된 기기
scripts/adhoc.sh add "iPad Pro" UDID   # 새 기기
```

UDID 확인: 기기를 Mac 에 USB 로 연결하고 Finder 사이드바에서 기기를 고른 뒤, 이름 아래의 모델 정보를 UDID 가 나올 때까지 누른다.
우클릭하면 복사할 수 있다.

기기를 새로 등록했으면 **반드시 2번을 다시 한다**. 등록하기 전에 만든 IPA 는 그 기기에 설치되지 않는다.

## 2. IPA 만들기

```bash
scripts/adhoc.sh                       # dist/ViewPort-adhoc.ipa
```

## 3. 설치

1. 기기를 USB 로 Mac 에 연결하고 잠금을 푼다. "이 컴퓨터를 신뢰하겠습니까?" 가 나오면 **신뢰**를 누른다.
2. 설치한다.

   ```bash
   scripts/adhoc.sh install            # 목록에서 골라 입력
   scripts/adhoc.sh install UDID       # 바로 설치
   ```

   Finder 에서 기기를 고르고 IPA 를 창으로 끌어다 놓아도 된다.
3. 홈 화면의 ViewPort 를 연다. Ad Hoc 앱은 개발자 모드를 켜거나 개발자를 신뢰하도록 설정할 필요가 없다.

IPA 파일을 기기에서 내려받아 여는 것만으로는 설치되지 않는다.

# TestFlight

## 1. 앱 등록 (웹에서 한 번)

App ID `dev.hysong.viewport` 는 등록돼 있다. 아래는 API 로 할 수 없다.

1. [App Store Connect](https://appstoreconnect.apple.com/apps) → **앱 → + → 새로운 앱**: 플랫폼 **iOS**, 이름(App Store 전체에서
   고유해야 하므로 `ViewPort` 가 안 되면 다른 이름. 기기에 보이는 이름은 그대로 ViewPort 다), 기본 언어 **한국어**,
   번들 ID **dev.hysong.viewport**, SKU `viewport`, 액세스 **전체 액세스**.
2. 만든 앱의 **TestFlight → 내부 테스트 → +** 로 그룹을 만들고 **자동 배포**를 켠 뒤 본인을 테스터로 추가한다.

## 2. 새 버전 올리기

```bash
scripts/testflight.sh                  # 지금 코드로 빌드해 업로드 (--no-upload: 빌드만)
```

처리에 몇 분에서 수십 분 걸린다.

**암호화(수출 규정)**: `ITSAppUsesNonExemptEncryption = NO` 로 신고해 두어 업로드마다 묻지 않는다. 근거:

- 잠긴 번들과 샤드는 XChaCha20-Poly1305·Argon2id, SMB 와 HTTPS 는 AES·TLS 등 공개된 표준 알고리즘만 쓴다. 독자 알고리즘은 없다.
- [Apple 기준표](https://developer.apple.com/help/app-store-connect/reference/export-compliance-documentation-for-encryption)에서
  OS 밖의 업계 표준 알고리즘에 필요한 서류는 프랑스 신고서뿐이고, 그것도 프랑스 App Store 에 배포할 때만이다. 지금은 내부 TestFlight 만 쓴다.
- 독자 암호화를 넣거나 프랑스 App Store 에 내면 다시 판단한다. Apple 은 면제 대상도 미국 정부에 연말 자체 분류 보고를 해야 할 수
  있다고 안내한다([문서](https://developer.apple.com/documentation/security/complying-with-encryption-export-regulations)).

기기에서는 TestFlight 앱을 설치하고 초대를 수락한 뒤 ViewPort 를 설치하고, **자동 업데이트**를 켜 둔다.

## 3. 60일마다 자동 갱신

Mac 의 **ShipYard** 앱이 맡는다. 마지막 업로드가 60일을 넘으면 마지막으로 올린 빌드를 빌드 번호만 바꿔 다시 올린다. 다시 컴파일하지 않으므로 개발 중인 코드는 섞이지 않는다. 그사이 `scripts/testflight.sh` 로 새 버전을 올리면 그 빌드가 기준이 되고 60일을 다시 센다.

```sh
shipyard status viewport       # 상태와 다음 갱신
shipyard refresh viewport      # 지금 바로 다시 올리기 (--dry-run: 검증까지만)
```

- `scripts/testflight.sh` 는 빌드한 아카이브를 `shipyard submit` 으로 넘긴다. 업로드와 보관은 ShipYard 가 한다.
- 이 Mac 이 켜져 있고 로그인돼 있어야 한다. 꺼져 있거나 잠들어 놓친 예약은 켜지면 바로 실행한다. 실패하면 알리고 다시 시도한다.
- Apple 이 요구하는 최소 SDK 가 올라가면 옛 빌드는 거절된다. 그때는 Xcode 를 업데이트하고 `scripts/testflight.sh` 로 새로 올린다.

# 앱 사용

## 사진·영상 불러오기

소스 추가(+)에서 고른다.

- **사진 앨범**: 전체 사진, 즐겨찾기, 비디오, 스크린샷, 직접 만든 앨범 등을 골라 소스로 추가한다. 읽기만 하며 사진 앱은 바뀌지 않는다.
  iCloud 에만 있는 원본은 뷰어에서 열거나 복사·내보내기를 할 때만 내려받는다. 목록, 썸네일, 영상 길이는 내려받지 않고 보여 준다.
- **폴더 추가 → 다른 위치**: iCloud Drive, USB 드라이브, 다른 앱의 폴더. 한 번 고르면 다음부터 선택 목록에 나온다.
- **폴더 추가 → 앱 폴더**: 파일 앱이나 Finder 로 ViewPort 에 넣어 둔 폴더. 앱을 지우면 내용도 지워진다.

### 숨김 앨범

iOS 는 잠긴 숨김 앨범을 다른 앱에 보여 주지 않고, 앱이 Face ID 로 여는 방법도 제공하지 않는다. 쓰려면 **설정 → 앱 → 사진**에서 숨김
앨범에 Face ID(암호)를 쓰지 않도록 바꾼다. 다시 잠그면 소스가 "연결되지 않음"이 되고, 태그와 점수는 남는다.
추가한 사진의 썸네일은 번들에 저장되므로, 가리고 싶다면 번들도 잠근다.

## 라이브러리를 앱 밖에 저장하기

새 번들 → **다른 위치**에서 폴더를 고르고 **여기에 만들기**. 여는 것도 번들 열기 → 다른 위치로 한다.

- USB 드라이브를 쓰는 동안에는 뽑지 않는다. 앱 밖의 번들은 변경을 바로 파일에 쓰는 방식(SQLite `TRUNCATE`)으로 연다.
- iCloud Drive 같은 동기화 폴더의 번들을 두 기기에서 동시에 열지 않는다. 데이터베이스가 충돌할 수 있다.
- 드라이브를 다시 꽂았을 때 iOS 가 접근을 되살려 주지 않으면 "다른 위치"에서 같은 폴더를 한 번 더 고른다.

## 알려진 제약

- 컷 편집(영상)과 Pro 편집 내보내기는 없다. Android 는 OS 미디어 기능, 데스크톱은 FFmpeg 를 쓰지만 iOS 쪽은 구현하지 않았다
  (`platform::editing_available`).
