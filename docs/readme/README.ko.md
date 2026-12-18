<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes 아이콘">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>내 컴퓨터의 실제 파일로 저장되는 빠르고 로컬 우선인 노트 워크스페이스.</b><br>
  macOS와 Windows를 위해 Rust + GPUI로 네이티브 렌더링됩니다. 리치 Markdown, 손그림 주석, 오프라인 수식과 Mermaid 다이어그램, Excalidraw 화이트보드, SQLite 데이터베이스, 컬러 Space, AI 에이전트 도구를 하나로. 무료·오픈 소스·텔레메트리 제로.
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · 한국어 · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="최신 릴리스"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI 상태"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64-lightgrey" alt="macOS arm64 및 Intel, Windows x64 및 ARM64">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Rust와 GPUI로 제작">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT 라이선스"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="macOS용 다운로드 (Apple Silicon 및 Intel)"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Windows용 다운로드 (x64 및 ARM64)"></a>
</p>

<p align="center">
  <a href="#다운로드"><b>다운로드</b></a> ·
  <a href="#기능">기능</a> ·
  <a href="#동기화-및-백업">동기화</a> ·
  <a href="#ai-에이전트와-함께-쓰기">AI 에이전트</a> ·
  <a href="#성능-및-아키텍처">성능</a> ·
  <a href="../../docs/BUILD_PLATFORMS.md">빌드 및 패키징</a> ·
  <a href="../../CONTRIBUTING.md">기여하기</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="반투명 사이드바에 폴더가 나열되고, 폴더 개요 화면에 썸네일이 포함된 노트 카드 묶음이 표시된 Oh-My-Notes 데스크톱 화면.">
</p>

> [!NOTE]
> Oh-My-Notes는 현재 **베타** 단계로 빠르게 발전하고 있습니다. 버그나 제안은 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues)에 올려 주세요. 현재 리뷰 여력을 집중하기 위해 PR보다 이슈 제보를 우선 권장합니다.

## Oh-My-Notes를 선택하는 이유

- **일반 파일, 종속성 제로.** 사이드바의 모든 폴더는 디스크의 실제 디렉터리입니다. Markdown은 `.md`, 리치 문서는 `.xml`, 보드는 `.excalidraw`, 데이터베이스는 `.sqlite`로 저장되어 Obsidian, VS Code, Git과 그대로 함께 쓸 수 있습니다.
- **네이티브 120 Hz GPU 속도.** Rust와 [GPUI](https://www.gpui.rs/)로 GPU에서 직접 렌더링하며 Electron이나 WebView 래퍼가 없습니다. 100만 자 문서에서 입력 시 프레임당 중앙값 `5.06 ms`(120 Hz 예산 `8.3 ms` 이내)를 유지합니다.
- **Space, 탭, 분할 화면.** 최상위 폴더를 컬러 **Space**와 **전역 즐겨찾기**로 정리하고, 다중 창·브라우저 스타일 탭·가로/세로 분할 창은 물론 집중·타자기·읽기·**Vim** 모드를 자유롭게 오갈 수 있습니다.
- **쓰기, 손그림 주석, 보드, 데이터베이스를 한곳에.** 실시간 Markdown 서식, 12가지 손그림 텍스트 주석, 오프라인 KaTeX 수식 및 Mermaid 다이어그램, 내장 Excalidraw 화이트보드, SQLite 데이터베이스를 가벼운 네이티브 앱 하나에 담았습니다.
- **기본 프라이버시 · 텔레메트리 제로.** 계정이나 공식 호스팅 클라우드가 없으며 크래시 로그는 로컬 디스크에만 남습니다. 업데이트 확인, 셀프호스트 동기화, 폰트 다운로드 역시 직접 설정하기 전에는 비활성화됩니다.

## 기능

### 작성 및 손그림 주석

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="제목, 일러스트, 네이티브 인라인 및 블록 KaTeX 수식이 표시된 Oh-My-Notes 노트 화면.">
</p>

- **실시간 Markdown과 리치 문서:** `#`, `-`, `[]`, `>` 입력 즉시 서식이 적용되며 `/` 메뉴로 제목(`H1`–`H9`), 목록, 할 일, 인용, 콜아웃, 다단 레이아웃, 셀 병합 표, 구문 강조 코드 블록, 커버, 문서 속성, 목차, 하위 페이지, 미리 알림, 카운트다운, 인라인 댓글을 삽입할 수 있습니다. `@멘션`과 `[[위키링크]]` 백링크를 지원하며 HTML 및 DocxXML 붙여넣기 구조를 유지합니다.
- **12가지 손그림 텍스트 주석:** 물결선, 동그라미, 형광펜, 손그림 밑줄, 직선, 점선 밑줄, 이중 밑줄, 취소선, 엑스표, 화살표, 괄호, 상자 등 12가지 스타일과 7가지 팔레트 색상을 부드러운 그리기 애니메이션과 함께 제공합니다.
- **오프라인 KaTeX 수식 및 Mermaid 다이어그램:** 인라인/블록 LaTeX 수식(`katex-rs`)과 네이티브 Rust Mermaid 다이어그램(`pele-rs`)을 완전 오프라인으로 렌더링하며 라이트/다크 테마에 자동 대응합니다.
- **글쓰기 모드, Vim 모드, 네이티브 맞춤법 검사:** 집중 모드, 타자기 모드, 문단 집중(`⌘⇧F`), 읽기 모드, 부드러운 커서, 본문만 확대 기능을 제공합니다. `⌘⇧J`(Windows `Ctrl+Shift+J`)로 **Vim 모드**(Normal/Insert/Visual, 블록 커서, Flash 점프, Which-Key 힌트, Normal 전환 시 IME 자동 해제)를 켤 수 있으며, 선택형 **macOS/Windows 기본 맞춤법 및 문법 검사**를 지원합니다.

### 무한 화이트보드

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="도표와 차트, 사진, 손글씨 레이블, 프레임, 연결 화살표, 스티커 메모가 배치된 Oh-My-Notes 화이트보드.">
</p>

노트 안에 Excalidraw 호환 화이트보드를 넣거나 excalidraw.com에서 바로 열리는 `.excalidraw` 파일로 저장할 수 있습니다. 도형, AutoShape, 자동 연결 화살표, 프리핸드, 텍스트, 스티커 메모, 프레임, 이미지 자르기, 올가미, 채우기, 레이저 포인터, 스포이드, 순서도 단축키, Mermaid→보드 변환, 도형 라이브러리를 갖추었으며 GPUI + `vello_cpu` 하이브리드 렌더러로 10,000개 이상의 도형도 부드럽게 다룹니다.

### Space, 탭, 분할 화면 및 실제 폴더

- **컬러 Space와 전역 즐겨찾기:** 최상위 폴더마다 고유 색상, 틴트 강도, 아이콘/이모지를 지정하고 `⌃⌘1`–`⌃⌘9`(macOS) 또는 `Alt+1`–`Alt+9`(Windows)로 즉시 전환하며 **전역 즐겨찾기**를 고정할 수 있습니다.
- **탭, 분할 창, 다중 창:** 고정 탭(`⌘T`, `⌘⇧T`, `⌘1`–`⌘9`), 드래그로 크기를 조절하는 가로/세로 분할 창, 다중 독립 창, 항상 위 고정(Always-on-Top), macOS 전역 빠른 노트(`⌥ Space`)를 지원합니다.
- **실제 폴더 탐색과 검색:** 카드 묶음 보기와 정렬 가능한 목록 보기, 실행 취소 가능한 드래그 이동, 단독 `.md` 파일 제자리 편집, `⌘J` 전체 검색, 정규식 찾기/바꾸기, 보관 기간 설정이 가능한 휴지통을 제공합니다.

### 구조화된 SQLite 데이터베이스

로컬 `.sqlite` 데이터베이스는 물론, 원하는 폴더를 그대로 **폴더 데이터베이스**로 열어 관리할 수 있습니다. **23가지 필드 유형**(텍스트, 단일/다중 선택, 사람, 날짜, 첨부 파일, 숫자, 체크박스, URL, 수식, 룩업, 자동 번호, 전화, 이메일, 위치, 바코드, 진행률, 통화, 평점, 관계 링크, 생성/수정 시각, 그리고 각 셀이 실제 노트가 되는 **노트 열**)과 필터, 정렬, 그룹화, 집계, CSV 가져오기를 지원합니다.

### 네이티브 글래스, 테마, 10개 언어 UI

- **Liquid Glass와 반투명 크롬:** macOS 네이티브 Liquid Glass / Vibrancy 및 Windows DWM 소재에 투명도 슬라이더와 전체 앱 반투명 옵션을 제공합니다(전체 화면에서는 자동 불투명).
- **문서 테마, 페이퍼 톤, 커스텀 CSS:** 4가지 기본 테마(**Feishu**, **Craft**, **Notion**, **Obsidian**), 5가지 **페이퍼 톤**(**Default**, **Warm**, **Sepia**, **Sage**, **Slate**), 자동 다크 모드(`⌃⌘D`), UI/문서/코드 글꼴 선택, 실시간 리로드 CSS([docs/THEMES.md](../../docs/THEMES.md))를 지원합니다.
- **10개 인터페이스 언어와 단축키 커스터마이징:** 영어, 중국어(간체/번체), 일본어, 한국어, 프랑스어, 스페인어, 아랍어(완전 RTL 및 문자 연결), 튀르키예어, 베트남어. `⌘ /`(Windows `Ctrl + /`)로 모든 단축키를 확인·변경·해제할 수 있습니다.

### 가져오기, 내보내기, 버전 기록

- **비파괴 가져오기:** **파일 › 다른 앱에서 가져오기…** 가 로컬 **Obsidian**(`[[위키링크]]` 유지), **Logseq**, **iA Writer**, **Typora**, **SiYuan**(데이터베이스를 테이블로 변환) 및 일반 Markdown 폴더를 원본 손상 없이 가져옵니다.
- **내보내기:** Markdown, HTML, SVG(보드), PDF 내보내기 및 바로 인쇄.
- **로컬 버전 기록 및 정리:** 저장할 때마다 스냅샷(기본 20개, 최대 30개)을 기록해 인라인 비교·이름 지정·원클릭 복원이 가능하며, 설정이나 `omn assets clean`으로 미사용 첨부 파일을 정리할 수 있습니다.

## 다운로드

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="macOS용 다운로드 (Apple Silicon 및 Intel)"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Windows용 다운로드 (x64 및 ARM64)"></a>
</p>

| 플랫폼 | 아키텍처 | 패키지 | 요구 사항 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13 이상 |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13 이상 |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809) 이상 |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS(Apple Silicon 및 Intel):** 해당하는 `.dmg`를 열어 **Oh My Notes**를 응용 프로그램 폴더로 끌어다 놓은 뒤 실행하세요(`.zip`도 동일한 `.app` 번들입니다).
- **Windows(`x64` 및 `ARM64` 설치 프로그램):** `-setup.exe`를 실행합니다. 기본값으로 현재 사용자에게만 설치되고 `omn.exe`를 `PATH`에 추가하며, 제거해도 노트는 지워지지 않습니다. SmartScreen이 뜨면 **추가 정보 → 실행**을 누르세요.
- **Windows(`x64` 및 `ARM64` 포터블):** `-portable.zip`을 풀어 `oh_my_notes.exe`를 실행하면 설정·로그·캐시가 실행 파일 옆 `data/` 폴더에 보관됩니다.

모든 릴리스와 `SHA256SUMS.txt`는 [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases)에서 확인할 수 있습니다. 소스 빌드는 [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md)를 참고하세요.

첫 실행 시 문서 폴더의 **Oh My Notes** 폴더에 대화형 **Getting started** 가이드가 열리며, 기존 노트는 덮어쓰지 않습니다.

## 동기화 및 백업

Oh-My-Notes는 공식 호스팅 클라우드를 운영하지 않습니다. 원하는 저장소에 직접 동기화하세요.

1. **내장 클라우드 스토리지 동기화(설정 › 동기화):** **S3 호환 버킷**(AWS S3, Cloudflare R2, MinIO, OSS, Backblaze B2), **WebDAV**(Nextcloud, Nutstore, NAS), **Google Drive**, **OneDrive**, **Dropbox**를 지원하며 클라이언트 암호화, 충돌 정책, 대량 삭제 보호, 자동 동기화, QR 설정 전송을 제공합니다.
2. **셀프호스트 Cloudflare Worker:** 내 Cloudflare 계정(D1 + Durable Objects + 선택 R2)에 실시간 동기화 서버를 배포해 종단간 암호화(E2EE)와 블록 단위 이력(`omn log`, `omn diff`, `omn blame`, `omn revert`)을 쓸 수 있습니다. 앱 내 배포, `omn sync deploy`, 또는 [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) 버튼으로 시작하세요. 안내: [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
3. **Git 미러 및 폴더 동기화:** `omn sync mirror`로 Git 원격에 미러링하거나 iCloud Drive, Syncthing, Git으로 로컬 파일을 직접 동기화할 수 있습니다.

## AI 에이전트와 함께 쓰기

앱에 포함된 `omn` CLI는 데스크톱 앱과 동일한 `fdl_core` 엔진으로 라이브러리를 읽고 편집합니다. 개요·블록 조회, `--expect-rev` 낙관적 잠금과 `--dry-run` 미리보기, 이동 시 링크 자동 갱신, 데이터베이스/보드/댓글 편집, 원자적 JS 트랜잭션(`omn run`), MCP stdio 서버(`omn mcp` / `omn mcp --app`)를 제공하며 텔레메트리를 전혀 보내지 않습니다.

1. **스킬 설치**([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), Node.js 필요):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # 또는 -a codex
   ```

2. **`omn`을 `PATH`에 추가:** macOS는 **설정 › Agent › 명령어 설치**(`~/.local/bin`에 링크), Windows는 설치 프로그램이 자동으로 `PATH`에 등록합니다.
3. **확인:** `omn ls`로 현재 열려 있는 폴더 목록을 확인하세요. 전체 안내: [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md), [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md).

### Codex 및 Claude MCP 플러그인

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

자세한 내용은 [integrations/codex/README.md](../../integrations/codex/README.md)와 [integrations/claude/README.md](../../integrations/claude/README.md)를 참고하세요.

## 성능 및 아키텍처

**1,001,307자**·549장 규모의 혼합 문서에서 100회 연속 작업 시 프레임 처리 시간:

| 작업 | P50 | P95 |
|---|---:|---:|
| 입력 | **5.06 ms** | 5.78 ms |
| 백스페이스 | **4.99 ms** | 5.55 ms |
| 스크롤 | **2.08 ms** | 4.14 ms |

120 Hz 디스플레이의 프레임 예산은 `8.3 ms`입니다. 백만 자 문서의 P95에서도 여유가 남습니다.

| 항목 | 값 |
|---|---|
| macOS 패키지 | 약 18 MB |
| Windows 설치 프로그램 | 약 14 MB |
| 런타임 | 순수 네이티브 Rust + GPUI — Electron, WebView 래퍼, 백그라운드 데몬 없음 |

<sub>측정 환경: Apple M5 Pro / 48 GiB, macOS 26.5, 릴리스 빌드. 재현 스크립트 및 벤치마크: [docs/PERFORMANCE.md](../../docs/PERFORMANCE.md).</sub>

| Crate | 경로 | 역할 |
|---|---|---|
| `oh_my_notes` | `.` | 데스크톱 GPUI 앱(`omn` 심볼릭 링크 / `--cli`로 CLI 겸용) |
| `fdl_core` | `crates/core` | GPUI 비의존 문서, Markdown/DocxXML, SQLite, 보드, Mermaid, 동기화 코어 |
| `oh_my_notes_cli` | `crates/cli` | 독립 `omn` CLI, JS 스크립트 런타임, MCP 서버 |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows 콘솔 심(`omn.exe`로 패키징) |

## 로드맵

- [x] 리치 문서 및 제자리 Markdown 편집(제목, 콜아웃, 표, 다단, 코드, 속성, 댓글, 백링크)
- [x] 12가지 손그림 텍스트 주석, 오프라인 KaTeX 수식, 네이티브 Rust Mermaid 다이어그램
- [x] 내장 및 단독 Excalidraw 화이트보드(`vello_cpu`로 10,000+ 도형 지원)
- [x] 컬러 Space, 전역 즐겨찾기, 다중 창, 탭, 가로/세로 분할 화면
- [x] SQLite 데이터베이스(23개 필드 유형, 그리드 보기, 폴더 데이터베이스)
- [x] 글쓰기 모드(집중, 타자기, 문단 집중, 읽기), Vim 모드, OS 네이티브 맞춤법/문법 검사
- [x] 네이티브 Liquid Glass, 4개 테마, 5개 페이퍼 톤, 실시간 CSS, 10개 UI 언어
- [x] Obsidian, Logseq, SiYuan, Typora, iA Writer 및 일반 Markdown 폴더 가져오기
- [x] `omn` CLI, 원자적 JS 스크립팅, 에이전트 스킬, Codex / Claude MCP 플러그인
- [x] 셀프호스트 동기화(S3, WebDAV, Google Drive, OneDrive, Dropbox, Cloudflare Worker E2EE, Git 미러)
- [x] 4대 데스크톱 정식 타깃: macOS Apple Silicon, macOS Intel, Windows x64, Windows ARM64
- [ ] 추가 데이터베이스 보기(칸반, 캘린더, 간트, 폼)
- [ ] 웹 클리퍼

## 기여하기

버그 제보와 제안은 [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues)에 올려 주세요. 빌드 및 코드 규칙은 [CONTRIBUTING.md](../../CONTRIBUTING.md)와 [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md)에 있으며, 기여자 목록은 [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)에서 볼 수 있습니다.

## 라이선스

소스 코드는 [MIT](../../LICENSE) 라이선스로 배포됩니다.

**Oh-My-Notes** 이름과 앱 아이콘은 MIT 라이선스 대상이 아니므로 포크 시 교체해 주세요.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
