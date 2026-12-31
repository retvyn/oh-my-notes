<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 아이콘">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>내 기기의 실제 파일로 저장되는 빠르고 로컬 우선인 크로스 플랫폼 노트 워크스페이스.</b><br>
  macOS와 Windows용 네이티브 Rust + GPUI 워크스페이스와 동일한 Rust 코어 기반의 경량 Android 스마트폰·태블릿 스튜디오를 제공합니다 — 리치 Markdown, 손그림 주석, Excalidraw 화이트보드, 다중 보기 SQLite 데이터베이스, 웹 클리퍼, AI 에이전트 도구를 하나로. 무료·오픈 소스·텔레메트리 제로.
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · 한국어 · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="최신 릴리스"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI 상태"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64%20%7C%20Android%20arm64--v8a%20%26%20Universal-lightgrey" alt="macOS arm64 및 Intel, Windows x64 및 ARM64, Android arm64-v8a 및 Universal">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Rust와 GPUI로 제작">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT 라이선스"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="macOS용 다운로드 (Apple Silicon 및 Intel)"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Windows용 다운로드 (x64 및 ARM64)"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-android.svg" height="54" alt="Android용 다운로드 (arm64-v8a 및 Universal)"></a>
</p>

<p align="center">
  <a href="#다운로드"><b>다운로드</b></a> ·
  <a href="#기능">기능</a> ·
  <a href="#동기화-및-백업">동기화</a> ·
  <a href="#ai-에이전트와-함께-쓰기">AI 에이전트</a> ·
  <a href="#성능-및-아키텍처">성능</a> ·
  <a href="#기여하기">기여하기</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="반투명 사이드바에 폴더가 나열되고, 폴더 개요 화면에 썸네일이 포함된 노트 카드 묶음이 표시된 Oh-My-Notes 데스크톱 화면.">
</p>

> [!NOTE]
> Oh-My-Notes는 현재 **베타** 단계로 빠르게 발전하고 있습니다. 사전 논의 없는 풀 리퀘스트 대신 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues)에 버그나 아이디어를 제보해 주세요.

## Oh-My-Notes를 선택하는 이유

- **일반 파일, 종속성 제로.** 모든 폴더는 디스크의 실제 디렉터리(`.md`, `.mdz`, `.xml`, `.excalidraw`, `.sqlite`)입니다. 기존 폴더를 그대로 열어 Obsidian, VS Code, Git과 함께 사용할 수 있습니다.
- **네이티브 120 Hz GPU 속도.** Electron이나 WebView 없이 Rust와 [GPUI](https://www.gpui.rs/)로 직접 렌더링하며, 100만 자 노트에서도 입력 P50 `5.06 ms`/프레임(120 Hz 예산 `8.3 ms` 이내)을 유지합니다.
- **기본 프라이버시, 텔레메트리 제로.** 계정·공식 클라우드 없이 크래시 로그는 로컬에만 저장되며, 선택형 XChaCha20-Poly1305 문서·폴더 암호화를 제공합니다. 셀프호스트 동기화·AI 다시 쓰기·글꼴 다운로드는 직접 켜기 전까지 비활성화되며, GitHub Releases 앱 내 업데이트는 설정에서 켜고 끌 수 있고 사용자가 클릭하기 전에는 절대 자동 재시작하지 않습니다.

## 기능

### 작성, 주석, 코드

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="제목, 일러스트, 네이티브 인라인 및 블록 KaTeX 수식이 표시된 Oh-My-Notes 노트 화면.">
</p>

- **실시간 Markdown과 리치 문서:** `#`, `-`, `[]`, `>` 단축 입력이나 `/` 메뉴로 즉시 서식을 적용합니다(`H1`–`H9`, 목록, 할 일, 콜아웃, 다단, 셀 병합 표, 커버, 속성, 목차, 하위 페이지, 미리 알림, 카운트다운, 인라인 댓글). `@멘션`, 백링크를 포함한 `[[위키링크]]`, **`![[페이지]]` 문서 임베드**(카드/인라인 미리보기 편집 및 순환 참조 보호), **나란히 멀티 이미지 행 및 비파괴 이미지 주석**, **서식 복사(포맷 페인터)**, **다중 커서 편집**(`⌘D` / `Ctrl+D`, `⌥+클릭`), HTML/Feishu 붙여넣기 구조를 보존하는 DocxXML 저장을 지원합니다.
- **스마트 코드 블록:** 구문 강조, 완전한 GFM 인라인 강조, 렌더링된 GFM Markdown 미리보기와 원문 소스 간 제자리 전환, 줄바꿈 꺼짐 블록에서의 매끄러운 가로 드래그 선택 및 전체 복사를 지원하며, 새 블록의 기본 언어/줄바꿈 설정 기억과 붙여넣기 시 언어 자동 감지를 제공합니다.
- **손그림 주석, 오프라인 수식 및 다이어그램:** 12가지 펜/형광펜 스타일과 7가지 색상(동작 줄이기 설정 준수), 라이트/다크 테마에 자동 대응하는 오프라인 KaTeX 수식(`katex-rs`)과 네이티브 Rust Mermaid 다이어그램(`pele-rs`).
- **글쓰기 모드, Vim, 교정 및 선택형 AI 다시 쓰기:** 집중, 타자기, 문단 집중(`⌘⇧F`), 읽기, 부드러운 커서, **Vim 모드**(`⌘⇧J` / `Ctrl+Shift+J`: Normal/Insert/Visual, Flash 점프, Which-Key, IME 자동 해제), 선택형 macOS/Windows 맞춤법 및 문법 검사, 그리고 선택형 **앱 내 AI 인라인 다시 쓰기**(OpenAI / Anthropic / Gemini / Ollama, BYOK, 인라인 Diff 검토 및 단일 실행 취소, 기본 꺼짐).

### 무한 화이트보드

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="도표와 차트, 사진, 손글씨 레이블, 프레임, 연결 화살표, 스티커 메모가 배치된 Oh-My-Notes 화이트보드.">
</p>

Excalidraw 호환 화이트보드를 노트에 삽입하거나 excalidraw.com과 호환되는 단독 `.excalidraw` 파일로 저장할 수 있습니다. **Heptabase 스타일 노트 카드**(캔버스에 노트 배치, 화살표 연결, 자동 레이아웃, 슬라이드 서랍에서 실시간 편집, 선택 영역을 연결 카드로 추출)를 비롯해 도형, AutoShape, 자동 연결 화살표, 프리핸드, 스티커 메모, 프레임, 이미지 자르기, 올가미, 채우기, 레이저 포인터, 스포이드, 순서도 단축키, Mermaid→보드 변환, 도형 라이브러리를 갖추었으며 GPUI + `vello_cpu` 하이브리드 렌더러로 10,000개 이상의 도형과 핀치 줌을 부드럽게 처리합니다.

### 다중 보기 SQLite 데이터베이스

- **23가지 필드 유형, 레코드 상세 본문 및 하위 데이터베이스 임베드:** 로컬 `.sqlite` 파일에 레코드를 저장하거나 원하는 폴더를 그대로 데이터베이스로 열어 관리합니다. 수식, 룩업, 관계, 진행률, 평점, 각 셀이 실제 노트가 되는 **노트 열**, **레코드 상세 서랍 내 본문 편집기**, **문서 내 하위 데이터베이스 임베드**, CSV 가져오기를 지원합니다.
- **5가지 네이티브 보기:** **표(그리드)**, **칸반**, **캘린더**, **간트 차트**, **양식**이 하나의 **ViewConfig**(필터, 정렬, 그룹화, 열 통계, 필드 표시/순서, 보기 레이아웃)를 공유하며 `omn table view`로 스크립팅할 수 있습니다.

### 웹 클리퍼

- **앱 내 클리퍼(`⌘⇧U` / `Ctrl+Shift+U`):** Readability 기반 추출로 **본문(Article)**, **전체 페이지(Full Page)**, **북마크(Bookmark)** 모드를 지원하며, 출처 속성(`source`, `clipped`, `author`, `published`, `site`, `tags`)을 기록하고 원격 이미지를 로컬 `.assets/`에 캐시합니다.
- **CLI 및 딥 링크:** `omn clip <url>`로 URL이나 파이프 HTML을 클립하거나(`--mode`, `--in`, `--tag`, `--no-images`, `--kind doc|md`, `--html -`), 외부 도구에서 `ohmynotes://clip`으로 페이지를 넘길 수 있습니다.
- **빌드 없는 브라우저 확장 프로그램:** [integrations/web-clipper/](../../integrations/web-clipper/README.md)의 Manifest V3 확장을 Chrome, Edge, Brave, Arc, Firefox(`Alt+Shift+C`)에 바로 불러와 사용하세요 — 백그라운드 워커 없음, 로컬 HTTP 데몬 없음, 텔레메트리 제로.

### Space, 외관, 라이브러리 도구

- **Space, 탭, 개요 및 읽기 위치:** 색상으로 구분되는 **Space**(`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`)와 **전역 즐겨찾기**, 고정 탭(`⌘T` / `⌘⇧T`), 드래그로 조절하는 가로/세로 분할, 다중 창, 항상 위 고정, macOS 빠른 노트(`⌥ Space`), 데스크톱과 Android에서의 **문서별 마지막 읽기 위치 자동 복원**(처음 열 때는 항상 맨 위에서 시작하며, 점진 로딩되는 대용량 Markdown에서도 정확히 복원), 넓은 화면에서는 본문 옆에 기본 펼침으로 표시되고 좁은 창·분할 창에서는 본문을 가리지 않도록 자동 접힘(필요 시 플로팅 열기)과 마지막 상태 기억을 지원하는 **문서 개요**(설정에서 `마지막 선택` / `펼친 상태` / `접힌 상태` 전역 지정 가능).
- **실제 폴더, 검색 및 보호:** 카드 묶음 보기 또는 정렬 가능한 목록 보기, 실행 취소 가능한 중첩 폴더 드래그 이동, 단독 `.md`/`.mdz` 제자리 편집, 현재 Space 범위 전체 검색(`⌘J`) 및 사이드바 자동 이동, 정규식 찾기/바꾸기, **문서·폴더 잠금**(OS 읽기 전용 보호 포함), **XChaCha20-Poly1305 문서·폴더 비밀번호 암호화**(잠금 시 검색·미리보기에서 제외, 유휴 자동 잠금 지원), 보관 기간 설정 가능한 휴지통.
- **네이티브 글래스, 워크스페이스 분위기, 테마, 10개 언어:** macOS Liquid Glass / Vibrancy 및 Windows DWM 반투명, 데스크톱과 Android 공통 6가지 **워크스페이스 분위기**(**햇살 초원**, **청람 아침 안개**, **따뜻한 한지**, **클린 스튜디오**, **옵시디언 나이트**, **별밤 산등성이**, 실사 풍경 배경 포함), 4개 문서 테마(**Feishu**, **Craft**, **Notion**, **Obsidian**), 5가지 **용지 색조**, 적응형 다크 모드(`⌃⌘D`), 실시간 리로드 커스텀 CSS([docs/THEMES.md](../../docs/THEMES.md)), 10개 UI 언어(RTL 아랍어 포함), 재지정 가능한 단축키(`⌘ /`).
- **가져오기, 내보내기, 버전 기록:** **Obsidian**, **Logseq**, **iA Writer**, **Typora**, **SiYuan** 및 일반 Markdown 폴더 비파괴 가져오기; **Word(`.docx`)**, **EPUB(`.epub`)**, 독립형 **`.mdz`** 아카이브, Markdown, HTML, SVG, PDF 내보내기 및 인쇄; 보관 기간을 설정할 수 있는 자동 로컬 스냅샷(기본값 무기한 보관), 선택적 **저장소 백엔드 우선 버전 기록**(오프라인용 로컬 보관 개수 설정·업로드 후 자동 정리·인라인 비교/복원/이름 변경)과 `omn assets clean`.

## 다운로드

| 플랫폼 | 아키텍처 | 패키지(`oh-my-notes-<version>-*`) | 요구 사항 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `macos-arm64.dmg` · `macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `macos-x86_64.dmg` · `macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `windows-x64-setup.exe` · `windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `windows-arm64-setup.exe` · `windows-arm64-portable.zip` | Windows 10/11 ARM64 |
| **Android** | `arm64-v8a` *(권장)* | `android-arm64-v8a.apk` | Android 8.0+ (API 26+) |
| **Android** | Universal (`arm64-v8a`, `armeabi-v7a`, `x86_64`) | `android-universal.apk` | Android 8.0+ (API 26+) |

- **macOS:** 해당하는 `.dmg`를 열어 **Oh My Notes**를 응용 프로그램 폴더로 끌어다 놓으세요(`.zip`에도 같은 `.app`이 들어 있습니다).
- **Windows 설치 프로그램(`-setup.exe`):** 사용자 단위로 설치되고 `omn.exe`를 `PATH`에 추가하며, 제거해도 노트는 삭제되지 않습니다(SmartScreen이 뜨면 **추가 정보 → 실행** 클릭).
- **Windows 포터블(`-portable.zip`):** 압축을 풀어 `oh_my_notes.exe`를 실행하면 설정과 캐시가 실행 파일 옆 `data/`에 저장됩니다.
- **Android(`.apk`):** 최신 64비트 ARM 스마트폰·태블릿에는 경량 `android-arm64-v8a.apk`(약 8.7 MB)를, 32비트 ARM이나 `x86_64` 기기·에뮬레이터에는 `android-universal.apk`(약 21 MB)를 설치하세요. 동일한 `fdl_core` Rust 엔진으로 동작하며 자동 가로/세로 반응형 레이아웃, 입체 포켓 폴더 카드, GPU 가속 세그먼트 컨트롤, 관성 드래그 바텀 시트 및 엣지 스와이프 서랍, LIFO 뒤로가기/Escape 스택, 다크 모드 대응 120 Hz 캔버스 화이트보드, 데스크톱 메타데이터를 보존하는 리치 문서 편집, SQLite 데이터베이스, WebDAV/S3/Cloudflare 동기화 및 로컬 Zip64 백업을 지원합니다.

바이너리와 `SHA256SUMS.txt`는 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)에 공개됩니다. 데스크톱 빌드(macOS `.app`, Windows 설치 버전 및 포터블)는 GitHub Releases에서 SHA-256 검증을 거친 **앱 내 자동/수동 업데이트**를 지원하며, 설정(`설정 › 정보` 및 `설정 › 네트워크 및 개인정보`)에서 **자동 업데이트**를 켜고 끌 수 있습니다. 다운로드가 끝나도 자동으로 재시작하지 않으며, **재시작하여 업데이트**를 클릭하면 열려 있는 문서를 먼저 저장한 뒤 안전하게 업데이트를 완료합니다. 첫 실행 시 문서 폴더의 **Oh My Notes** 폴더에 대화형 **Getting started** 가이드가 열리며 기존 파일은 건드리지 않습니다.

## 동기화 및 백업

원하는 방식으로 동기화하고 백업하세요(공식 호스팅 클라우드 없음):

1. **내장 클라우드 동기화(설정 › 동기화 및 백업):** 자체 **S3 호환 버킷**(S3, R2, MinIO, Aliyun OSS, B2), **WebDAV**(Nextcloud, Nutstore, NAS), **Google Drive**(내 드라이브, 공유 드라이브, 숨김 `appDataFolder` 지원; 원격 폴더 탐색·생성 및 공유 드라이브/폴더 링크·ID 바로 붙여넣기 가능), **OneDrive**, **Dropbox**를 연결하며 비차단 백그라운드 동기화(즉시 취소 및 실시간 진행률), O(변경 수) 단일 요청 증분 델타 동기화(Google Drive `/changes`, OneDrive `/delta`, Dropbox 커서, WebDAV RFC 6578 `sync-collection`), 6방향 병렬 전송 및 문서 우선 폴더별 스트리밍 동기화, 수백 MB~GB급 대용량 첨부 파일을 위한 상수 메모리 종단 간 바이트 스트리밍 전송 및 청크 E2EE(S3 멀티파트 업로드 및 TLS `close_notify`/EOF 새 연결 재시도 지원), `If-Match` 조건부 버전 충돌 방지, 업로드 무결성 및 백엔드 기본 해시 무다운로드 검증(S3 멀티파트 ETag·OneDrive `quickXorHash` 지원, 원격 해시 미제공 시 예산 제한 스트리밍 검증 폴백), iCloud 자리 표시자 및 SQLite WAL 일관성 스냅샷 보호, 데스크톱/CLI 통합 Space 바인딩, Android 예약/저장 시 자동 동기화 및 원격 버전 기록 복원, 저장소 백엔드 우선 버전 기록(업로드 후 로컬 자동 정리 및 오프라인 폴백), 충돌 정책, 대량 삭제 보호, QR 설정 전송을 제공합니다.
2. **로컬 전체 백업(설정 › 동기화 및 백업):** 모든 노트 Space와 비민감 앱 설정을 원자적 Zip64 스냅샷으로 원하는 로컬 폴더에 보관합니다(원격 백엔드 설정 없이 iCloud Drive, 로컬 마운트된 OneDrive, NAS에 적합). 예약 자동 백업, 최대 백업 수 설정(기본값 제한 없음, 초과 시 가장 오래된 아카이브 자동 정리), 복원 전 안전 스냅샷과 기기 간 경로 재매핑을 지원하는 **백업 파일 관리**로 안전하게 복원·삭제할 수 있습니다.
3. **셀프호스트 Cloudflare Worker:** 내 Cloudflare 계정(D1 + Durable Objects + 선택 R2)에서 E2EE와 블록 단위 이력(`omn log`, `omn diff`, `omn blame`, `omn revert`)을 지원하는 프라이빗 실시간 동기화를 운영합니다. **설정 › 동기화 및 백업**, `omn sync deploy`, 또는 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost)로 배포하세요 — 안내: [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
4. **Git 미러 및 폴더 동기화:** `omn sync mirror`로 폴더를 Git에 미러링하거나 iCloud Drive, Syncthing, Git으로 일반 파일을 직접 동기화할 수 있습니다.

## AI 에이전트와 함께 쓰기

동봉된 `omn` CLI는 데스크톱 앱과 `fdl_core`를 공유해 개요와 블록 읽기/편집(`--expect-rev`, `--dry-run`), 웹 클립, 데이터베이스 보기, 보드 및 댓글 편집, 원자적 JS 트랜잭션(`omn run`), stdio 기반 MCP 서버(`omn mcp`)를 제공하며, 변경 사항은 자동 스냅샷과 함께 열려 있는 창에 실시간 반영됩니다.

1. **에이전트 스킬 설치**([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), Node.js 필요):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 또는 -a codex; -a 생략 시 대화형 선택
   ```

2. **`omn`을 `PATH`에 추가:** macOS는 **설정 › Agent › 명령줄 도구 설치**를 클릭하거나 `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`을 실행하세요. Windows는 설치 프로그램이 `omn.exe`를 자동으로 추가합니다.
3. **확인:** `omn ls`로 열려 있는 폴더를 확인합니다. 에이전트는 [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md)를 통해 직접 설치할 수 있습니다(전체 레퍼런스: [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)).

### Codex 및 Claude MCP 플러그인

Codex와 Claude에 `omn` 및 `omn_run` stdio MCP 도구를 직접 제공합니다:

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

자세한 내용은 [integrations/codex/README.md](../../integrations/codex/README.md)와 [integrations/claude/README.md](../../integrations/claude/README.md)(Windows `omn.exe` 설정 포함)를 참고하세요.

## 성능 및 아키텍처

**1,001,307자**, 549장 혼합 문서에서 100회 연속 작업 시 프레임 시간(120 Hz 예산: `8.3 ms`):

| 작업 | P50 | P95 |
|---|---:|---:|
| 입력 | **5.06 ms** | 5.78 ms |
| 백스페이스 | **4.99 ms** | 5.55 ms |
| 스크롤 | **2.08 ms** | 4.14 ms |

**규모:** macOS `arm64` DMG 약 26 MB · Windows `x64` 설치 프로그램 약 27 MB · Android `arm64-v8a` APK 약 8.7 MB · 백그라운드 데몬 없음.

**코어 엔진 및 검증:** 제로 할당 SIMD 검색(1.35 MB 문서 약 0.09–0.11 ms, CJK 26× / ASCII 5× 가속), Myers diff(최대 35× 가속), 단일 블록 서식 토글(1,000× 이상 가속), 경로·심볼릭 링크 안전 격리 및 SQLite WAL 사이드카 정리를 포함한 약 1.3 GB/s 로컬 Zip64 백업, 상한이 있는 XML 중첩/표 스팬 파싱, 논블로킹 MCP stdin 및 고정 라이브러리 격리, 데스크톱 서명 업데이트·외부 링크/번들 실행 보호, 엄격한 CSP와 허용 목록 기반 Android WebView XSS/SVG 정화·오리진 샌드박스 서빙·경합 안전 편집/버전 복원 경로와 함께 **115개 Z3 형식 불변식 증명**(`formal/z3/verify.sh`), 멱등성·버그 이력 속성 테스트 및 15개 정적 위생 게이트(`python3 scripts/lint.py`)를 갖추었습니다.

<sub>측정 환경: Apple M5 Pro / 48 GiB, macOS 26.5, 릴리스 빌드. 결정적 코어 할당·지연 예산 게이트: `python3 tools/perf/check_core_budget.py`; 전체 검증 스위트: `python3 scripts/check.py --full`.</sub>

### 워크스페이스 크레이트

| Crate | 경로 | 역할 |
|---|---|---|
| `oh_my_notes` | `.` | 데스크톱 GPUI 앱(`omn` 심볼릭 링크 / `--cli`로 CLI 겸용) |
| `fdl_core` | `crates/core` | GPUI 비의존 문서, Markdown/DocxXML, SQLite 데이터베이스, 보드, Mermaid, 웹 클리퍼, 동기화/백업 코어 |
| `oh_my_notes_cli` | `crates/cli` | 독립 `omn` CLI, JS 스크립트 런타임, MCP 서버 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 콘솔 심(`omn.exe`로 패키징) |
| `oh_my_notes_android` | `crates/android` | Android 스마트폰·태블릿 앱(`android/` + `android-web/`)을 구동하는 JNI 네이티브 코어(`cdylib`) |

## 기여하기

버그 제보와 기능 요청은 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues)에 남겨 주세요. 로컬 검증은 `python3 scripts/lint.py`, `bash formal/z3/verify.sh`, `python3 scripts/check.py --full`로 실행합니다. 전체 기여자: [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## 라이선스

소스 코드는 [MIT](../../LICENSE) 라이선스로 배포되며, 포함된 아이콘 `assets/icons/`(MIT)와 `assets/editor-icons/`(MIT / Lucide ISC)는 원래 라이선스를 따릅니다. **Oh-My-Notes** 이름과 앱 아이콘은 MIT 라이선스에서 제외되며 포크 시 교체해야 합니다.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
