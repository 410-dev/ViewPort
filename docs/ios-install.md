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

```bash
scripts/testflight-refresh.sh --install      # 예약 등록 (--uninstall 로 해제)
scripts/testflight-refresh.sh --force        # 지금 바로 다시 올리기
```

매일 15:23 에 확인해, 마지막 업로드가 60일을 넘었으면 **마지막으로 올린 빌드를 빌드 번호만 바꿔** 다시 올린다. 다시 컴파일하지
않으므로 개발 중인 코드는 섞이지 않는다. 그 사이 `scripts/testflight.sh` 로 새 버전을 올리면 그 빌드가 기준이 되고 60일을 다시 센다.

- 보관본: `~/Library/Application Support/ViewPort-release/`. 지우면 새 버전을 올릴 때까지 갱신할 수 없다.
- 기록: `~/Library/Logs/ViewPort-testflight.log`. 실패하면 macOS 알림이 뜨고 다음 날 다시 시도한다(만료까지 30일 여유).
- 이 Mac 이 켜져 있고 로그인돼 있어야 한다. 꺼져 있던 날은 건너뛴다.
- Apple 이 요구하는 최소 SDK 가 올라가면 옛 빌드는 거절된다. 그때는 Xcode 를 업데이트하고 `scripts/testflight.sh` 로 새로 올린다.

# 앱 사용

## 사진·영상 넣기

iOS 는 앱이 다른 폴더를 경로로 읽지 못하게 한다. ViewPort 가 볼 수 있는 곳은 자기 폴더뿐이다.

- 기기에서: **파일** 앱 → 나의 iPhone(iPad) → **ViewPort** 에 폴더를 복사한다.
- Mac 에서: Finder → 기기 → **파일** 탭 → ViewPort 로 끌어다 놓는다.

그다음 앱에서 새 번들을 만들고 "앱 폴더" 아래의 폴더를 소스로 추가한다. 앱을 지우면 이 폴더의 내용도 지워진다.

## 알려진 제약

- 사진 앱 보관함은 직접 읽지 못한다.
- 동영상 썸네일·정보 읽기, 컷 편집과 Pro 편집 내보내기는 없다. Android 는 OS 미디어 기능, 데스크톱은 FFmpeg 를 쓰지만
  iOS 쪽은 아직 구현하지 않았다(`platform.rs` 의 `imp`).
- 소스와 최근 번들을 절대 경로로 저장한다. iOS 는 앱을 업데이트할 때 앱 폴더의 경로를 바꿀 수 있어, 그러면 번들을 다시 열고
  소스 폴더를 다시 지정해야 한다. 파일은 그대로 남는다.
