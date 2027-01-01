# CLAUDE.md

이 저장소에서 작업하는 Claude Code를 위한 안내서. 사용자와는 **한국어**로 대화한다.

ViewPort는 이미지·영상 미디어 관리 앱이다. Tauri 2 + Rust 백엔드, SvelteKit(Svelte 5, adapter-static SPA) 프론트엔드,
SQLite(rusqlite bundled). 대상 플랫폼: Windows, macOS, Linux, Android, iOS.
설계 결정의 원문은 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)에 있다. 설계를 바꾸면 그 문서도 함께 고친다.

## 명령어

```bash
npm install                      # 프론트엔드 의존성
npm run tauri dev                # 앱 개발 실행
npm run check                    # svelte-check (TS/Svelte 타입 검사)
cargo test --workspace           # 전체 Rust 테스트
cargo test -p vp-query           # 크레이트 하나만
cargo test -p vp-db spec_query     # 이름으로 필터링한 테스트
npm run tauri build -- --bundles msi   # Windows MSI (target/release/bundle/msi/)
```

- 선택적 실제 환경 테스트: `VP_TEST_FFMPEG=<ffmpeg 폴더>`, `VP_TEST_SMB='{"host":..,"share":..,"username":..,"password":..}'`,
  `VP_TEST_ORT=<onnxruntime 라이브러리> VP_TEST_MODELS=<모델 팩 폴더>`(`cargo test -p vp-ml --features onnx`),
  `VP_TEST_HEIC=<썸네일이 안 되는 HEIF 파일>`(썸네일 경로를 단계별로 출력).
  환경 변수가 없으면 해당 테스트는 건너뛴다.
- dev 프로필에서도 의존성은 `opt-level = 2`로 빌드한다(이미지 디코딩·SQLite가 너무 느려서). 첫 빌드는 오래 걸린다.
- FFmpeg는 번들에 포함하지 않는다(GPL). 앱 폴더 → 설정 경로 → `PATH` 순으로 찾고, 없으면 영상 썸네일·길이·변환만 꺼진다.
- HEIF 디코더(libheif)도 번들에 넣지 않는다. Windows용 DLL은 `scripts/build-libheif.ps1`로 `native/windows-x64/libheif/`에
  만들어 커밋하고, 앱은 그 매니페스트(빌드 시 내장)와 해시가 맞는 파일만 받아 쓴다(`heif.rs`). DLL을 바꾸면 앱도 다시 빌드.

## 구조

Cargo 워크스페이스(`crates/*` + `src-tauri`), edition 2024.

| 크레이트 | 역할 |
|---|---|
| `vp-core` | 공용 타입, `settings.rs` = **모든 튜닝값의 단일 출처** (`Settings` 번들별, `AppSettings` 기기별) |
| `vp-query` | 고급 검색 언어: `lang`(다국어 별칭) → `parser`(AST+span) → `analyze`(필드 레지스트리) → `compile`(SQL) / `render`(AST→로케일 텍스트) |
| `vp-db` | 스키마 마이그레이션(`schema.rs`, `PRAGMA user_version`), 미디어·확장 필드·저장 쿼리·통계, 검색 실행. 통합 테스트는 `tests.rs` |
| `vp-driver` | `MediaDriver` trait + `DriverRegistry`. `local`, `smb`(feature `smb`, 순수 Rust `smb2`), `shard`(feature `shard`) |
| `vp-bundle` | `.vpbun` 레이아웃, `info.json`, 버전 호환 검사(`BUNDLE_FORMAT_VERSION`) |
| `vp-scan` | 드라이버로 소스(또는 `Scope` 폴더들) 순회 → 바뀐 것만 DB 기록. 목록·크기 읽기는 작업자가 앞서 나란히, 기록은 순회 순서. 사라지면 missing, 옮기면 같은 항목(ARCHITECTURE '스캔') |
| `vp-thumb` | 썸네일 생성, append-only 팩 파일(`thumbs/NNNNNN.pack`) |
| `vp-cache` | 선점형 청크 풀 메모리 캐시(LRU, 읽는 중 항목은 축출 안 함) |
| `vp-media` | 외부 FFmpeg/ffprobe: 분석, 프레임 추출, 고호환 변환(HW 인코더 → libx264) |
| `vp-crypto` | Argon2id 키 도출, XChaCha20-Poly1305 봉인(통째·조각 단위), 키 래핑 |
| `vp-shard` | 샤드 저장소(`.vpshard`): 작은 파일 다수를 4 GiB 미만 청크로 묶음, 선택적 암호화, 최적화·검증·재구축 |
| `vp-edit` | 사진 편집: 임의 각도 회전·크롭(`vp_core::edit::EditSpec`), 원래 형식으로 저장(EXIF·ICC 유지, EXIF 방향은 적용 후 지움) |
| `vp-ml` | 이미지 분석: 모델 팩(`manifest.json`), ONNX Runtime 동적 로드(feature `onnx`, 데스크톱만)·실행 장치 순서(CUDA→DirectML→CPU), 검출 출력 해석, 얼굴 정렬, 태거, 묶기. DB 비의존 |

의존 방향: `src-tauri → vp-* → vp-core`. **vp-query는 DB에 의존하지 않는다** — `(sql, params)`만 만들고 컬럼 매핑은 주입받는다.

### src-tauri
- `lib.rs`: `AppState`(열린 `Workspace` 하나, `DriverRegistry`), 커맨드 등록, 커스텀 URI 스킴 등록.
- `applog.rs`: 앱 로그 파일(설정 폴더 `viewport.log`, `log.max_bytes`에서 `viewport.old.log`로 교체). 사용자가 설정 '일반 › 로그'에서
  복사·열기한다. 진단에 필요한 실패(디코더 로드, 썸네일 실패 사유와 시도한 경로)는 `applog::warn`/`info`로 남긴다.
- 테스트 실행 파일도 Common Controls v6 매니페스트가 필요하다(`build.rs`가 `windows-app-manifest.xml`을 모든 링크 대상에 넣음).
  없으면 `TaskDialogIndirect` 때문에 테스트가 시작조차 못 한다(0xc0000139).
- `windows.rs`(보조 창, 화면 가리기, 트레이, 전역 복원 단축키), `audio.rs`(마스터 음량), `tasks.rs`(진행 상황 레지스트리).
  메인 창은 하드웨어 가속 설정을 WebView 인자에 반영하려고 `tauri.conf.json`이 아닌 코드에서 만든다.
  창을 만드는 커맨드는 반드시 `async`여야 한다(동기 커맨드는 메인 스레드에서 돌아 Windows WebView2가 교착 → 빈 창).
- `workspace.rs`: 열린 번들. 쓰기/읽기 DB 연결 분리(WAL), 잠긴 번들은 인메모리 DB 하나를 주기적으로 재암호화해 저장,
  상위 버전 번들은 임시 작업 사본 + 수동 저장.
- `commands.rs`: 모든 `#[tauri::command]`. 오류는 `error.rs`의 `CmdError { code, message, detail }`로 반환하고
  프론트엔드는 `code`로 분기한다(예: `locked`).
- `media.rs`(`vpmedia://`, HTTP Range 지원, 캐시 경유), `thumbs.rs`(`vpthumb://`, 없으면 즉시 생성),
  `video.rs`(probe 백필·변환), `archive.rs`(zip 번들 해제, zip slip 방지), `secrets.rs`(OS 자격 증명 저장소),
  `recent.rs`(기기별 상태: 최근 번들, `AppSettings`), `vault.rs`(번들 id별로 저장한 비밀번호, 생체 인증 후 열기) +
  `biometric.rs`(macOS·iOS LocalAuthentication, Android `biometricAuth`), `shards.rs`(샤드 소스: 열기·키·만들기·연결·가져오기·풀기·최적화·재암호화),
  `shard_props.rs`(샤드 안 항목 속성: DB 트리거의 `meta_rev`로 바뀐 것만 샤드의 `.viewport/props/`에 쓰고, 스캔·잠금 해제 때 가져옴.
  얼굴·인물 그룹도 `vp-db::face_sync`로 uid·변경 시각 기준 양방향 병합, 임베딩은 `embeddings_in_shard`일 때만),
  `mirror.rs`(소스 미러: 미러가 복사한 파일만 추적·교체·삭제, 원본·대상이 둘 다 있을 때만 동기화),
  `watch.rs`(로컬 소스 폴더 감시 → 바뀐 폴더만 `commands::scan_scoped`),
  `ml.rs`(이미지 분석 작업·묶기·인물 커맨드. 결과는 `vp-db::faces`, 자동 값은 `x.people`/`x.characters`/`x.auto_tags`에 `auto:*` 출처로).
  모델·ONNX Runtime은 번들하지 않는다(`models/README.md`).
- `edit.rs`: 사진·영상 편집(`edit_media`, 사본 저장/원본 덮어쓰기). 영상은 FFmpeg, Android는 Media3(`platform::edit_video`).
  덮어쓰면 `media_replaced`(트리거가 썸네일·분석·변환본 정리)·얼굴 상자·구간 반복을 옮기고 `media::forget`으로 캐시를 비운다.
- `projects.rs`: Pro 편집의 비디오 프로젝트(번들 `projects/`의 파일, 잠긴 번들은 암호화): 목록·저장·링크 재연결, 폴더로 내보내기·가져오기(같은 파일은 링크),
  렌더링(FFmpeg `vp_media::project`, Android Media3 `ProjectRenderer.kt`). 모델과 `RenderPlan`은 `vp_core::project`(ARCHITECTURE 'Pro 편집').
- iOS 네이티브 기능은 `src-tauri/ios/native.m`(C 함수, `build.rs`가 컴파일) ↔ `ios.rs`. 메인 스레드에서 부르지 않는다. `@available`은 Rust 링크에서
  실패하므로 `respondsToSelector:`로 확인한다. `photos.rs`: 사진 앨범 소스(드라이버 `photos`, iOS만 등록, 읽기 전용).
- `dedup.rs`: 중복 파일 찾기(크기 → 앞뒤 해시 → 전체 SHA-256, 샤드는 저장된 해시, `media_hash` 캐시)와 처리(삭제,
  샤드 안 공간 최적화 = `Shard::link` 공유 본문), 기록(`dup_report`, 라이브러리에만).

### 프론트엔드 (`src/`)
- `routes/+page.svelte`가 기기 설정(`prefs.svelte.ts`)을 불러온 뒤 `StartScreen` ↔ `Library` 전환. `app.css`가 디자인 토큰
  (다크 기본, `data-theme="light"`)과 알약형 기본 컴포넌트(`.btn`, `.icon-btn`, `.seg`, `.input`, `.switch`, `.dialog`)를 정의한다.
- `Library.svelte`가 조합: `shell/Sidebar`, `shell/Toolbar`, `views/*`(그리드·목록·트리), `panel/RightPanel`(미리보기/결합/정보),
  `StatusBar`(작업 진행), `query/QueryModal`(쿼리 명령어 편집기), `settings/SettingsPanel`, `SourceDialog`, `Viewer`,
  `people/PeopleView`(인물·캐릭터 그룹, 이름 붙이기·합치기·"이 사람 아님"), `dedup/DedupDialog`(중복 파일 찾기·처리·기록),
  `edit/Editor`(뷰어 안 편집기, 기하 계산은 `edit/geometry.ts`가 `vp_core::edit` 미러). 파일을 덮어쓴 항목은
  `edit/versions.svelte.ts`의 버전이 미디어·썸네일 URL에 붙어 WebView 캐시를 피한다.
  컷 편집과 Pro 미리보기(`ProLayer`, 멈춘 상태에서 훑을 때만)의 탐색은 `edit/steady.svelte.ts`를 거친다: `seeked`는 프레임이 화면에 나왔다는 뜻이 아니므로(옛 프레임이 다시 나오기도 한다)
  `requestVideoFrameCallback`으로 목표 프레임을 확인한 뒤 다음 탐색을 시작하고, 그동안 캔버스가 영상을 덮는다.
- `pro/`: Pro 편집기(설정 `pro.enabled`가 켜져 있을 때만). `model.ts`(Rust 모델 미러 + 순수 편집 연산), `editor.svelte.ts`(상태, 모든 변경은 `change()`),
  `ProEditorView`(배치) → `ProViewport`/`ProLayer`(미리보기), `ProTimeline`, `ProMedia`, `ProClip`, `ProOutput`, `ProPrefs`, `ProExport`; `ProjectsView`(비디오 프로젝트),
  `FileBrowser`(모든 파일). 열린 프로젝트는 창마다 하나이고 `ProHost`가 `+page.svelte`에서 맨 위에 띄운다(`pro.svelte.ts`의 `openProject`/`closeProject`).
- `views/`: 모든 보기는 `ViewProps`(`views/types.ts`)를 받고 `Selection`·`briefs` 캐시를 공유한다. 새 보기는 `views/index.ts`의
  `VIEWS`에, 새 열은 `views/columns.ts`의 `COLUMNS`에 항목 하나로 추가한다. 그리드·목록은 기본 스크롤바 대신
  `SectionScrollbar`(드래그, 구간 선, 드래그 중 구간 이름)를 쓴다. 구간은 검색 결과의 `sections`(가장 우선하는 정렬 키가
  바뀌는 위치: 폴더·날짜·첫 글자, `vp-db::search_sections`)이고, 스크롤 위치는 `views/scroll.ts`가 `scrollKey`(소스·폴더·쿼리)별로
  기억해 결과가 다시 오거나 보기가 다시 만들어져도 그 자리로 돌아간다.
- 정렬은 폴더별로 라이브러리에 저장된다(`view_sort` 표 ↔ `Workspace.view_sorts` 메모리 ↔ `views/sorts.svelte.ts`). 없으면 위 폴더를
  따르고 '전체 미디어'의 기본은 만든 날짜 내림차순. 탐색 중에는 메모리만 읽고 바꿀 때 그 행 하나만 쓴다. 폴더 이동·삭제처럼 행이
  바뀌는 DB 작업 뒤에는 `ws.reload_view_sorts()`와 프론트엔드 `loadSorts(path, true)`를 부른다.
- `settings/schema.ts`: 설정 패널 레이아웃(데이터). 각 필드는 `bundle`(번들 `Settings`) 또는 `app`(기기 `AppSettings`) 경로를 가리킨다.
  패널은 한 번에 한 섹션만 그린다: 넓은 창은 사이드바, 760px 이하는 목록 → 페이지(모바일은 전체 화면). `DESKTOP_ONLY`/`MOBILE_ONLY`는
  기기별로 빼고, `TUNES`에 넣은 세부 설정은 그 기능을 켰을 때만 보인다.
- `viewer/`: 실험적 기능의 뷰어 제스처(`RatingArc`+`arc.ts`, `TagMenu`). 그리기만 하고 손가락은 `Viewer.svelte`가 따라간다(ARCHITECTURE '실험적 기능').
- `tasks.svelte.ts`: 백엔드 작업 레지스트리(`src-tauri/src/tasks.rs`, `task` 이벤트)의 미러.
- `lib/api.ts`: 모든 `invoke` 래퍼와 백엔드 타입 미러. 커맨드를 추가·변경하면 여기 타입도 맞춘다.
- `lib/query.ts`: 편집기용 토크나이저·자동완성·호출 위치 파싱. `normalize`·연산자 허용 규칙·`POSTFIX_OPS`·항 수가
  `vp_query`와 **미러**이므로 함께 수정한다.
- `lib/i18n.svelte.ts` + `lib/i18n/<언어>.ts`: UI 문자열 사전. 키 집합은 `ko.ts`가 정의하고 다른 언어는 `Record<Key,string>`라
  누락 시 타입 오류. 언어 추가는 사전 파일 + `LOCALES` 등록. 런타임 키(`task.*`, `qop.*`, `qerr.*`)는 `tx()`로 조회.
- `lib/keys.ts`: 키 바인딩(설정 `keys`에서 읽음).
- 창: `routes/+page.svelte`가 창 라벨(`main`/`viewer-N`/`library-N`)로 화면을 고른다. 뷰어는 `ViewerShell`(분할, 최대 3)이
  `Viewer` 패널들을 감싼다. 창 사이 데이터 변경은 `sync.ts`의 `broadcast`/`onSync`로 알린다 — 공유 데이터를 바꾸는 코드는 꼭 호출한다.
- 미디어 정보·확장 필드 값을 바꾸거나 편집을 저장하는 새 경로는 성공 뒤 `toast.svelte.ts`의 `done(what, n)`으로 완료 알림을 띄운다
  (여러 항목이면 n개로 한 번).
- 소리는 `audio.svelte.ts`(백엔드 `audio.rs` 미러)만 쓴다. 미디어 요소의 음량·음소거를 직접 정하지 말고 `audible()`을 따른다.
- 화면 가리기는 **Esc 빠른 두 번 누름**(`privacy.panic_keys` + `panic_double_ms`)이다. `routes/+layout.svelte`가 캡처 단계에서
  처리하며 뷰어·몰입 모드에서도 같다. 한 번 누름은 원래 기능(대화 상자·드롭다운·뷰어 닫기, 검색어 지우기)을 그대로 한다.
  몰입 모드(`immersive.svelte.ts`, 전체 화면에서 자동)에서는 한 번 누름이 몰입 모드만 나간다.
- 드롭다운은 WebView 기본 `<select>`/`<datalist>`를 쓰지 않는다. `ui/Select.svelte`, `ui/Combobox.svelte`(목록 값 제안·전체 목록 버튼·인라인 자동완성, IME 조합 중에는 강조만),
  공용 `ui/Dropdown.svelte`(body로 portal, 고정 위치)를 쓴다.
- 쿼리 편집기 모달은 열에서 고르거나 입력할 때마다 미완성 조건을 텍스트에 바로 쓴다(`live()`). 넣을 자리는 `query/build.ts`의 `placeAt`이
  정한다: 커서가 단어나 조건 중간이면 그 뒤의 가장 가까운 유효한 자리, 필요한 연결어는 앞뒤로 `put`이 붙인다. 그 자리는 텍스트에 커서
  모양으로 늘 보인다(`QueryInput`의 `mark`). 커서가 있는 기존 조건은 값·비교를 제자리에서 고치고, 다른 조건 종류를 고르면 그 뒤에 새로 넣는다.
  묶음(괄호)은 '묶음 시작/끝'으로 짝을 맞춰 넣고, 텍스트를 선택한 채 누르면 선택한 조건들을 감싼다. '다음 조건'은 연결어(그리고/혹은)까지
  미리 쓴다. 폭 640px 이하에서는 네 열이 슬라이드(조건 → 값 → 비교 → 연결)가 되고, 새 조건·묶음을 시작할 때만 첫 슬라이드로 간다(편집을
  마칠 때는 그 자리). 슬라이드는 WebView의 smooth 스크롤이 느려서 직접 움직인다(`go()`).
- 필터 창(`query/FilterPopover`)과 쿼리 편집기는 메인 검색창과 Pro 미디어 브라우저(`ProMedia`)가 함께 쓴다.
- 오버레이 열림·닫힘 모션은 `ui/motion.ts`(`fade`/`pop`/`slide`, 대화 상자는 CSS로 열리고 `out:`으로 닫힘, 길이는 `--t-pop`. 빌드된 CSS는 `220ms`를 `.22s`로 줄이므로 CSS 시간 값은
  `motion.ts`의 `ms()`로 읽는다 — `parseFloat`로 읽으면 릴리즈에서만 애니메이션이 0.22ms가 된다),
  작은 오버레이의 바깥 누름 닫기는 `ui/dismiss.ts`(`use:dismiss`)를 쓴다. 모션은 OS 설정(`prefers-reduced-motion`)이 아니라
  앱 설정 `ui.reduce_motion`만 따른다(Windows에서 애니메이션 효과가 꺼져 있으면 OS 설정은 늘 reduce).
- `{#if x}` 안의 `transition:`/`out:` 매개변수에 `x`의 값을 쓰지 않는다. 닫힐 때 매개변수를 다시 읽는데 `x`가 이미 null이라 예외가 나고
  요소가 화면에 남는다. `{#each x ? [x] : [] as v (v.키)}`로 감싸면 닫히는 동안에도 값이 유지된다(`Viewer.svelte`의 아치·태그 목록).
- 분할 보기 분할선을 끄는 동안 패널은 다시 배치하지 않고 시작 크기 그대로 축소해 그린다(큰 이미지 재래스터화 깜빡임 방지).
- 폴더는 여러 개 선택할 수 있다(`Selection.folders`, 항목과는 함께 선택하지 않음). `Selection.folder`는 하나만 선택됐을 때만 값이 있다.
- 뷰어 확대·패닝은 `zoom.svelte.ts`(`ZoomPan`, 배율 1 = 화면 맞춤). 확대 중에는 드래그가 넘기기가 아니라 패닝이다.
- 모바일(Android): 파일·폴더 선택은 항상 `pick.svelte.ts`를 쓴다(`@tauri-apps/plugin-dialog`의 `open`/`save` 직접 호출 금지).
  새 오버레이·대화 상자는 열려 있는 동안 `back.svelte.ts`의 `onBack`으로 닫기를 등록한다. 호버로만 보이는 컨트롤은
  `@media (hover: none)`에서 항상 보이게 한다. 저장소 경로를 하드코딩하지 않는다(`/storage/emulated/0`은 보안 폴더·작업 프로필에서 다름 → `storage_roots`). 네이티브 기능은 `platform.rs` ↔ `gen/android/.../ViewPortPlugin.kt`.
  원본 미디어는 앱 자체 루프백 HTTP(`media_server.rs`)로 읽으므로 릴리즈에서도 127.0.0.1 평문 접속을 허용한다
  (`res/xml/network_security_config.xml`, 디버그는 `src/debug`의 같은 파일이 전부 허용). 애니메이션·미디어 확인은 디버그가 아닌 릴리즈 빌드로, 에뮬레이터에서 한다(아래 'Android 테스트는 에뮬레이터로').
  APK 빌드는 아래 'APK 빌드 요령'을 따른다.

### APK 빌드 요령 (Windows — 예전 방식, Windows 기기는 이제 없다. 지금은 아래 Mac 섹션을 따른다)

환경 변수 네 개를 같은 셸에서 맞춘 뒤 빌드한다(PowerShell):

```powershell
$sdk = "$env:LOCALAPPDATA\Android\Sdk"
$env:ANDROID_HOME = $sdk
$env:NDK_HOME = "$sdk\ndk\30.0.16248370"                      # 설치된 NDK 버전 폴더
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr" # 시스템 JDK(Zulu 17 등) 말고 Android Studio JBR
New-Item -ItemType Directory -Force C:\gtmp | Out-Null
$env:JAVA_TOOL_OPTIONS = "-Djdk.net.unixdomain.tmpdir=C:\gtmp"
npm run tauri android build -- --apk --target aarch64          # 릴리즈. 디버그는 --debug 추가
```

- **`Unable to establish loopback connection`**(Gradle 실패)은 JDK가 내부 통신용 Unix 도메인 소켓을 임시 폴더에 못 만들어서
  난다(긴 경로·8.3 단축 이름 `HOYOUN~1`·공백). 위처럼 `jdk.net.unixdomain.tmpdir`을 짧은 경로로 주면 된다. Claude Code에서
  돌릴 때는 명령 샌드박스도 로컬 소켓을 막으므로 샌드박스 밖에서 실행해야 한다.
- Rust 부분(`target/aarch64-linux-android/release`)은 첫 빌드에 수 분 걸리고 이후에는 캐시된다. Gradle 단계만 실패했으면 같은
  명령을 다시 돌리면 빠르다.
- **릴리즈 서명**: `gen/android/keystore.properties`(git 제외)가 키스토어 경로·비밀번호·별칭을 담고, `app/build.gradle.kts`가
  있으면 릴리즈 빌드를 그 키로 서명한다(없으면 서명 안 된 APK). 키스토어는 저장소 밖 `%USERPROFILE%\.viewport\signing\
  viewport-release.jks`(별칭 `viewport`, CN=ViewPort). **이 파일과 비밀번호를 잃으면 같은 앱으로 업데이트할 수 없으니 백업한다.**
  새로 만들거나 덮어쓰지 않는다.
- 결과물: `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk`. 서명 확인:
  `& "$sdk\build-tools\36.0.0\apksigner.bat" verify --print-certs <apk>`(인증서 SHA-256 `619e672c…e9a24d6f`).
- 추가한 날짜(`media.added_ms`)는 파일이 그 자리에 들어온 시각: macOS는 Finder의 '추가된 날짜'(`ATTR_CMN_ADDEDTIME`),
  Windows·Linux는 만든 시각(birth time), Android는 MediaStore `DATE_ADDED`(`platform::media_added`), 모르면 처음 스캔한 시각.
  스캔은 더 이른 값으로만 고친다. SMB·샤드는 스캔 시각이고, 미러가 만든 사본은 원본의 값을 받는다(`copy_added_to`).
- 미디어 종류는 `image`/`video`/`nonmedia`. `nonmedia`(기타 파일)는 미리보기·뷰어에 넣지 않고 내보내기만 한다.
- 이미지를 화면에 그릴 때는 원본 `mediaUrl` 대신 `displayUrl(brief, viewer.display_max_px)`를 쓴다(큰 이미지는 축소 사본).
- 글꼴: 한국어 고정폭 글꼴을 쓰지 않는다. 기본은 시스템 고딕, 사용자가 설정에서 바꾼다(`ui.font_ui`, `ui.font_editor`).

## 핵심 규칙과 불변식

- **하드코딩 금지**: 용량, 개수, 시간, 비율, 워커 수, 키 바인딩 등 튜닝값은 `vp-core/src/settings.rs`에 필드로 추가하고
  `src/lib/settings/schema.ts`에 노출한다. 모든 설정 구조체는 `#[serde(default)]` — 구버전/신버전 설정 파일 모두 로드돼야 한다.
- **미디어 식별자는 `(source_id, rel_path)`**. 절대 경로를 DB에 저장하지 않는다. 번들 내 미디어는 `bundle` 드라이버 소스로
  번들 루트 기준 상대 경로. 소스 재연결(다른 PC) 시 태그·통계가 보존돼야 한다.
- **워크스페이스는 여러 소스(디렉터리)를 동시에 가진다** — `source` 테이블 한 행 = 불러온 디렉터리 하나.
- **DB 스키마 변경은 `schema.rs`의 `MIGRATIONS` 배열 끝에 추가만** 한다. 기존 항목은 절대 수정하지 않는다.
  번들 레이아웃 호환이 깨지면 `BUNDLE_FORMAT_VERSION`을 올린다.
- **자동 저장**이 기본. 예외는 앱보다 상위 버전 번들을 사용자 인가 후 연 경우(`OpenMode::ManualSaveOnly`)뿐.
- **잠긴 번들**: DB·설정·썸네일은 암호화, 평문 DB가 디스크에 남으면 안 된다. 미디어 원본·`converted/`는 암호화하지 않는다.
  `info.json`은 항상 평문(공개 가능한 정보만, `bundle_version` 필수).
- **비밀번호·자격 증명**은 번들 평문 설정에 저장하지 않는다(`ConfigKind::Secret` → OS 키체인 또는 암호화된 번들).
- **I/O 스케줄링**: 새 읽기 경로는 `ws.driver()`를 거쳐 `sched::Paced`의 적용을 받게 하고, 뷰어·썸네일 경로는 `sched::run(Class::…)`으로
  감싼다(그 밖은 백그라운드로 취급되어 뷰어가 바쁠 때 양보한다).
- **지연 최소화**: 파일은 수 KB~수 GB. UI 스레드·커맨드에서 큰 파일을 통째로 읽지 말고 `read_at` 기반 스트리밍, 백그라운드 작업,
  세마포어(`thumb_permits`, `prefetch_permits`)를 사용한다. 화면에 보이는 것이 먼저 처리돼야 한다.
- 백그라운드 작업은 `Workspace.closed` 플래그를 확인해 번들이 닫히면 멈춰야 한다.
- **진행 상황 보고**: 시간이 걸릴 수 있는 작업은 `tasks::begin`/`begin_with_cancel`로 `Task`를 만들어 진행량을 갱신한다.
  파일 전체 읽기는 `workspace::read_tracked` 또는 `tasks::ReadTracker`를 거쳐 느린 저장 장치에서도 진행 상황이 보이게 한다.

## 고급 검색 언어 요점

- 문법: `조건(파라미터:파라미터:...)`를 `그리고`/`혹은`/`아님`과 괄호로 결합. 키워드·필드명·연산자는 다국어 별칭이며
  공백·대소문자를 무시하고 비교(`lang::normalize`).
- 연산자 파라미터는 위치 무관(`점수(5:이상)` = `점수(이상:5)`). 값만 주면 숫자형은 `같음`, 텍스트형은 `다음을 포함`.
- **복합 정렬은 순차 안정 정렬: 마지막 정렬이 최우선 키**. `정렬(A) 그리고 정렬(B) 그리고 정렬(C)` ≡ `ORDER BY C, B, A, id`.
  AND로 연결된 정렬은 위치와 무관하게 쿼리 전체에 적용, NOT 안이나 OR 직속이면 오류.
- 날짜 `이후`/`이전`은 둘 다 그날을 포함. 로컬 시간대 오프셋은 컴파일 컨텍스트로 받는다.
- 저장 쿼리는 언어 중립 AST(JSON)로 보관하고 표시할 때 로케일로 렌더한다.
- 기본 조건은 `fields.rs`의 `base_fields()`, 확장 조건(태그·점수·장르·메모·사용자 정의)은 DB의 필드 정의에서 레지스트리로 들어온다.
  확장 필드 타입: 정수, 실수, 문자열, 열거형(다중 값), 범위 정수(min/max), 켬/끔(`toggle`, 켬만 1로 저장하고 끔은 값 없음 → `좋아요(아니오)`는 부정으로 컴파일).
  기본 필드 `x.favorite`(좋아요): 모바일 뷰어에서 위로 쓸면 표시, 아래로 쓸면 해제(`viewer.swipe_favorite_up`·`swipe_favorite_down`로 방향마다 따로).
  휴대폰에서는 해제 거리보다 더 내리면 항목이 작아지며 놓으면 뷰어를 닫는다(`viewer.pull_close*`). 뷰어를 닫으면 보기는
  마지막으로 본 항목 위치로 스크롤한다(`selection.revealing`).

## 확장 지점 (향후 기능을 위해 유지할 것)

- **새 스토리지 드라이버**(WebDAV, FTP, VeraCrypt 볼륨): `MediaDriver` + `DriverFactory` 구현 후
  `DriverRegistry::with_builtin()`에 등록. 설정 폼은 `config_schema()`로 자기 기술하므로 UI는 수정할 필요가 없어야 한다.
  선택 기능(`write`/`rename`/`delete`/`local_path`)은 `capabilities()`로 알린다.
- **기본 조건 추가**: `base_fields()`에 `FieldDef::column(...)` + `ko`/`en` 이름·별칭. 컬럼 별칭(`m.`, `s.`, `src.`)은 검색 쿼리 기준.
- **자동 태깅/인식**: 확장 필드 값은 `origin`(user / auto:<provider>)으로 출처를 구분한다. 자동 생성 값이 수동 값을 덮어쓰지 않게 유지.
- **샤드**(`.vpshard`, 설계는 ARCHITECTURE '샤드 저장소'): 번들 안(`shards/`)이나 밖 어디든 소스 하나 = 샤드 하나. 샤드 항목의
  썸네일·변환본은 샤드 안에 둔다(`THUMB_IN_SOURCE`, `VARIANT_IN_SHARD`). 샤드 마스터 키는 잠긴 번들의 소스 설정에만 기억한다.
  청크 형식을 바꾸면 `SHARD_FORMAT_VERSION`을 올리고, 옛 앱이 읽을 수 있는 추가라면 `min_reader_version`은 그대로 둔다.
  새 샤드는 가장 낮은 형식(v1)으로 만들고, 옛 앱이 못 읽는 기능(링크, v2)은 처음 쓸 때 그 샤드만 `require_version`으로 올린다.
- 하드웨어 가속은 `AppSettings.hardware`(기기별)로 제어한다: `gpu`, `gpu_rasterization`, `zero_copy`(WebView 인자),
  `video_decode` + `ffmpeg_hwaccel`(FFmpeg `-hwaccel`, 실패 시 소프트웨어 재시도), `video_encode` + `encoders`(시도 순서).

## 영상 재생

하이브리드: WebView `<video>` 우선, 재생 불가 포맷은 FFmpeg 리먹스/트랜스코드 변환본(`converted/<id>.mp4`)으로 폴백.
`playback.fallback_mode` = `auto` | `always` | `never`. 파일 단위 배너에 "이 파일을 무시 목록에 추가"
(`FLAG_IGNORE_PLAYBACK_WARNING`). 영상은 항상 반복 재생.

## 작업 방식

- `main` 브랜치에 직접 커밋하고, 작업이 끝나면 기본으로 `origin main`에 push한다.
- 변경 후 `cargo test --workspace`와 `npm run check`가 통과해야 한다. 쿼리 언어를 바꾸면 `vp-query` 단위 테스트와
  `vp-db/src/tests.rs`(실제 SQLite 검색) 양쪽에 케이스를 추가한다.
- 코드 주석·식별자는 영어, 문서(README, ARCHITECTURE)와 UI 기본 로케일은 한국어.

### 빌드·앱 테스트는 Mac(`hoyounsong@m1max`)에서

Windows가 아닌 환경(원격 Linux 세션 등)에서 작업할 때는 **APK 빌드와 Android 앱 테스트를 Mac에서 한다**. 64 GB·10코어라
처음부터 빌드해도 8분 안팎이고, Android SDK·NDK(`29.0.14206865`)·JDK(zulu-21)·Rust `aarch64-linux-android` 타깃·
에뮬레이터가 이미 있다. 원격 Linux 컨테이너는 느리고 GTK가 없어 `src-tauri`도 빌드되지 않는다
(그곳에서는 `cargo test --workspace --exclude viewport`).

- 접속: `ssh hoyounsong@m1max '<명령>'`(Tailscale). **이 호스트의 ssh는 원격 명령이 실패해도 늘 0으로 끝난다** — 종료 코드로
  판단하지 말고 출력 표지(`BUILD_OK`, `echo RUNNING` 등)를 grep한다. 원격 셸은 zsh이고 PATH에 `/opt/homebrew/bin`·`~/.cargo/bin`이
  없을 수 있으니 명령 앞에서 export한다. adb는 `~/Library/Android/sdk/platform-tools/adb`.
- 소스: `~/tmp/viewport-build`(이 저장소의 클론). 먼저 `main`에 push한 뒤 거기서 `git pull`(없으면 `git clone`)한다.
- 빌드: `nohup ~/tmp/viewport-build/scripts/build-android-mac.sh > ~/tmp/vp-build.log 2>&1 &` 후 로그의 `BUILD_OK`를 기다린다.
  결과는 `~/tmp/ViewPort.apk`.
- **서명 키는 하나: Mac의 표준 Android 디버그 키**(`CN=Android Debug`, SHA-256 `186fa628…3a329048`, 별칭 `androiddebugkey`,
  비밀번호 `android`). 사용자 휴대폰에 깔린 앱이 이 키로 서명돼 있어 그래야 덮어 설치(업그레이드)가 된다. Mac에서도, 원격
  Linux(LXC) 세션에서도 이 키로만 서명한다.
  - Mac: `~/.android/debug.keystore`. LXC: 같은 파일을 `/root/.android/debug.keystore`에 복사해 둔다
    (없으면 `scp hoyounsong@m1max:.android/debug.keystore /root/.android/`).
  - 각 클론의 `src-tauri/gen/android/keystore.properties`(git 제외)가 그 파일을 가리키면 Gradle이 릴리즈 APK를 바로 서명한다
    (`storeFile=<경로>`, `storePassword=android`, `keyAlias=androiddebugkey`, `keyPassword=android`). 결과는
    `app-universal-release.apk`. 파일이 없으면 `build-android-mac.sh`가 서명되지 않은 APK를 같은 키로 직접 서명한다.
  - **다른 키로 서명하지 않는다.** 예전 LXC의 `/root/debug.jks`(`CN=ViewPort Debug`, `44144da8…`, 지금은
    `/root/debug.jks.unused-44144da8`)는 따로 만든 키라 업그레이드가 거부됐다. Windows 릴리즈 키(`619e672c…`, 위 'APK 빌드 요령')는
    Windows 기기가 없어 더 이상 쓰지 않는다.
  - 올리기 전에 `apksigner verify --print-certs`로 SHA-256이 `186fa628…`인지 확인한다.
- 에뮬레이터: AVD `vptest2`(android-35 google_apis arm64, pixel_7, 1080×2400). `vptest`는 잠금 화면 PIN이 있어 쓰지 않는다.
  `nohup emulator -avd vptest2 -no-snapshot -no-audio -no-boot-anim &` → `adb wait-for-device` → `sys.boot_completed`.
  `/sdcard/Pictures/vpt`에 테스트 이미지·영상이 있다. 시간 확인용 영상은 `ffmpeg -f lavfi -i testsrc2=size=720x1280:rate=30:duration=60`
  (왼쪽 위에 재생 시각·프레임 번호가 찍힘)으로 만들어 push한다. 앱을 새로 깔면 라이브러리는 UI로 만든다(새 번들 → 앱 폴더 →
  여기에 만들기, 폴더 추가 → 내부 저장소 › Pictures › vpt).
- 확인: 스크린샷은 Mac에서 `adb exec-out screencap -p > x.png; sips -Z 800 x.png`로 줄여 가져온다(좌표는 ×3). 누른 채 유지하는
  동작은 `adb shell input motionevent DOWN/MOVE/UP x y`로 나눠 중간에 캡처하고, 애니메이션은 `screenrecord` + `ffmpeg -vf fps=60,crop=…`
  + `tile`로 중간 프레임을 본다. 에뮬레이터는 소프트웨어 디코딩이라 2배속 이상 영상은 실제 배속보다 느리게 측정된다(약 1.5배).
- 끝나면 `adb emu kill`. 업로드는 이 세션의 `scripts/upload-temp.py`로 하거나, Mac에서 APK를 `scp`로 가져와 올린다(항상 10회,
  아래 '작업 완료 루틴' 5).

### Mac·Linux 빌드 (사용자가 요청할 때)

- **Mac**: Mac의 `~/tmp/viewport-build`에서 `APPLE_SIGNING_IDENTITY=- npm run tauri build -- --target universal-apple-darwin --bundles app,dmg`.
  Apple 배포 인증서가 없어 임시(ad-hoc) 서명이고 공증도 없다 → 내려받은 앱은 처음 열 때 시스템 설정에서 허용해야 한다.
  결과: `target/universal-apple-darwin/release/bundle/dmg/`. APK 빌드와 같은 클론을 쓰므로 동시에 돌리지 않는다.
- **iOS·iPadOS**: `scripts/adhoc.sh` → `dist/ViewPort-adhoc.ipa`(등록한 기기에만 설치). 기기 등록·설치·제약은 `docs/ios-install.md`.
  TestFlight 는 `scripts/testflight.sh`(새 버전)와 ShipYard 앱(`shipyard status viewport`, 60일마다 마지막 업로드의 보관본을 빌드 번호만 바꿔 다시 올림. 따로 예약하지 않는다).
  iPadOS WebView의 UA는 Mac이므로 기기 판별은 `platform.ts`의 `isMobile`만 쓴다. iOS 저장소는 앱의 Documents와,
  시스템 선택기로 고른 앱 밖의 폴더다(`ios.rs`의 `places`: 북마크로 다시 연다).
  앱을 업데이트하면 앱 폴더의 절대 경로가 바뀌므로 저장해 둔 경로는 `vp_core::container::current`를 거쳐 읽는다.
  릴리즈 프로필의 `panic`은 `unwind`로 둔다. `abort`면 빠르게 넘길 때 WebKit 예외로 앱이 꺼진다(iOS·macOS, `Cargo.toml` 주석).
  번들 ID는 iOS만 `dev.hysong.viewport`다(`src-tauri/tauri.ios.conf.json`). `com.viewport.app`은 다른 개발자가 Apple에 이미 등록했다.
  다른 플랫폼은 기존 설치·데이터 때문에 `com.viewport.app`을 유지한다.
- **Linux x86_64**(`.deb`, AppImage): `scripts/build-linux.sh <소스> <작업 폴더>`를 x86_64 리눅스에서 root로. remote-devel의
  `/root/viewport-build`에 준비된 루트가 있다(1코어, 컴파일 약 30분). 5800x-u(16코어, 약 10분)는 꺼져 있을 때가 있다. Ubuntu 22.04
  격리 루트를 만들어 그 안에서 빌드하므로 호스트에 설치하는 것이 없고, 2022년 이후 배포판에서 돌아간다(호스트에서 바로 빌드하면 그
  배포판의 glibc 이상에서만 실행). 첫 실행 10분 안팎, 약 5 GB. 소스는 `git archive HEAD | ssh root@5800x-u 'tar -x -C <폴더>'`로 보낸다(remote-devel도 같다).
  AppImage에는 GStreamer 플러그인(H.264·AAC·VP9 등, FFmpeg 제외)이 함께 들어간다(`bundleMediaFramework`).

### Android 테스트는 에뮬레이터로

Android에 영향이 있는 변경(UI·애니메이션·제스처·미디어 로딩·네이티브 기능)은 데스크톱 브라우저 확인으로 끝내지 않고
**Android 에뮬레이터에 릴리즈 APK를 설치해 확인한다**. 데스크톱 Chromium·디버그 빌드에서는 멀쩡해도 릴리즈 WebView에서만
깨지는 문제가 있었다(축소된 CSS 시간 값, 평문 HTTP 차단, 터치 탭 중 스타일 재계산).

- AVD: `vptest`(`system-images;android-35;google_apis;arm64-v8a`, pixel_7). 없으면 `sdkmanager`로 이미지를 받고
  `avdmanager create avd -n vptest -k <이미지> -d pixel_7`. 실행: `emulator -avd vptest -no-snapshot -no-audio -no-boot-anim`
  (백그라운드, 샌드박스 밖), `adb wait-for-device` 후 `sys.boot_completed`가 1이 될 때까지 기다린다.
- 설치·데이터: `adb install -r <apk>`, 합성 이미지(위·아래·가운데에 글자를 넣은 그라디언트 JPEG)를 `adb push`로
  `/sdcard/Pictures/<폴더>`에 넣고 `adb shell appops set com.viewport.app MANAGE_EXTERNAL_STORAGE allow`. 라이브러리·소스는
  UI로 만들거나 DevTools에서 `__TAURI_INTERNALS__.invoke('create_bundle'|'add_local_source'|'scan_source', …)`로 만든다.
- 조작: `adb shell input tap/swipe`(실제 터치). 좌표 = CSS px × `devicePixelRatio` + WebView의 `screenY`. 화면은
  `adb exec-out screencap -p`. 에뮬레이터는 느리므로 탭 사이에 충분히 기다리고, 결과가 이상하면 먼저 탭이 맞았는지 본다.
- 측정: WebView DevTools는 디버그 빌드, 또는 릴리즈에 `tauri` 크레이트의 `devtools` 기능을 **임시로** 켠 빌드(커밋하지 않음)에서
  열린다. `adb forward tcp:9333 localabstract:webview_devtools_remote_<pid>` 후 CDP(`/json` → WebSocket `Runtime.evaluate`)로
  요소의 위치·`getAnimations()`를 프레임마다(`requestAnimationFrame`) 기록한다. 느리게 보려면 `--t-pop`/`--t-med`나
  `windows.switch_anim_ms`를 늘린다(단, 최종 확인은 기본 속도로).
- DevTools 없는 최종 릴리즈 APK는 `adb shell screenrecord`로 녹화하고 `ffmpeg -vf fps=60`으로 프레임을 뽑아 중간 프레임이
  있는지 본다(애니메이션이 한 프레임에 끝나면 동작하지 않는 것).
- 끝나면 `adb emu kill`로 에뮬레이터를 끈다.

### 작업 완료 루틴

빌드해도 될 만큼 작업이 끝나면(사용자가 따로 말하지 않아도) 다음을 순서대로 한다.

1. `cargo test --workspace`와 `npm run check` 통과 확인.
2. `main`에 커밋하고 `git push origin main`.
3. APK 빌드(릴리즈 + `--target aarch64`. Mac에서 — 위 '빌드·앱 테스트는 Mac에서', 서명은 Mac 디버그 키 `186fa628…`)와 MSI 빌드(Windows가 있을 때만)
   (`npm run tauri build -- --bundles msi`). 둘 다 `npm run build`로 같은 `.svelte-kit`을 만들므로 **동시에 돌리지 말고 하나씩** 돌린다(백그라운드는 괜찮음). APK 서명 인증서 SHA-256을 확인한다.
   이 단계는 사용자가 묻거나 시키지 않아도 한다. 테스트·커밋만 하고 끝내지 않는다.
4. **에뮬레이터 테스트(필수)**: 빌드 환경이 Mac(이 Mac에서 직접이든 `ssh hoyounsong@m1max`든)이면, 사용자가 테스트를 건너뛰라고
   따로 말하지 않는 한 **매번** 방금 만든 릴리즈 APK를 에뮬레이터(`vptest2`)에 설치해 이번 변경을 직접 조작해 확인한다
   (위 'Android 테스트는 에뮬레이터로'·'빌드·앱 테스트는 Mac에서'). Android와 무관해 보이는 변경이어도 앱이 뜨고 바뀐 화면이
   정상인지는 본다. 결과(무엇을 눌러 무엇을 확인했는지)를 사용자에게 알리고, 끝나면 `adb emu kill`.
   테스트 데이터(구간 반복 등)가 남아 결과를 흐리면 먼저 정리하거나 그 영향을 구분해서 보고한다.
5. **APK는 빌드 호스트와 무관하게 항상** temp.hysong.dev에 **최대 다운로드 10회**로 올리고 링크를 사용자에게 알린다(묻지 않는다.
   MSI는 올리지 않고 `target/release/bundle/msi/` 경로만 알림):
   `python -I scripts/upload-temp.py <apk> ViewPort-<버전>-<커밋>.apk 10`
   (`<apk>`는 Mac 빌드면 `~/tmp/ViewPort.apk`, 이 클론에서 빌드했으면
   `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk`. 원격 Mac에서 빌드했으면 `scp`로 가져와
   이 세션에서 올리거나 Mac의 클론에서 같은 스크립트로 올린다). 업로드는 네트워크가 필요하므로 샌드박스 밖에서 실행한다.
