<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes アイコン">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>ローカルファーストで高速な、実ファイルベースのデスクトップノート。</b><br>
  macOS と Windows 向けのネイティブ Rust + GPUI ワークスペース。リッチな Markdown、手描き風注釈、Excalidraw ホワイトボード、マルチビュー SQLite データベース、Web クリッパー、AI エージェント連携をひとつに。無料・オープンソース・テレメトリゼロ。
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · 日本語 · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="最新リリース"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI ステータス"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64-lightgrey" alt="macOS arm64 と Intel、Windows x64 と ARM64">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Rust と GPUI で構築">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT ライセンス"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="macOS 版をダウンロード（Apple Silicon・Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Windows 版をダウンロード（x64・ARM64）"></a>
</p>

<p align="center">
  <a href="#ダウンロード"><b>ダウンロード</b></a> ·
  <a href="#機能">機能</a> ·
  <a href="#同期とバックアップ">同期</a> ·
  <a href="#ai-エージェントとの連携">AI エージェント</a> ·
  <a href="#パフォーマンスとアーキテクチャ">パフォーマンス</a> ·
  <a href="../../docs/BUILD_PLATFORMS.md">ビルドとパッケージング</a> ·
  <a href="../../CONTRIBUTING.md">コントリビュート</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="半透明のサイドバーにフォルダが並び、フォルダ一覧にカバー付きノートカードの束を表示した Oh-My-Notes のデスクトップ画面。">
</p>

> [!NOTE]
> Oh-My-Notes は現在 **ベータ版** として急速に進化しています。不具合報告やアイデアは、事前の相談なくプルリクエストを送る代わりに [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) へお寄せください。

## Oh-My-Notes を選ぶ理由

- **ロックインのない実ファイル管理。** すべてのフォルダはディスク上の本物のディレクトリ（`.md`、`.xml`、`.excalidraw`、`.sqlite`）。既存フォルダをそのまま開き、Obsidian・VS Code・Git と共存できます。
- **ネイティブ 120 Hz の GPU 速度。** Electron や WebView を使わず Rust + [GPUI](https://www.gpui.rs/) で直接描画。100 万文字のノートでも入力処理は中央値 `5.06 ms`/フレーム（120 Hz の `8.3 ms` 予算内）です。
- **オールインワンのローカル環境。** ノート、手描き風注釈、オフライン KaTeX/Mermaid、Excalidraw ボード、5 ビュー対応 SQLite データベース、Web クリッパー、空間（Spaces）を軽量なネイティブアプリひとつに統合。
- **既定でプライベート・テレメトリゼロ。** アカウント不要・公式クラウドなし・クラッシュログはローカル保存のみ。更新確認・セルフホスト同期・フォント取得も明示的に有効化するまで通信しません。

## 機能

### 書く・注釈する・コードを書く

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="見出し、図版、ネイティブ描画のインラインおよびブロック KaTeX 数式を含む Oh-My-Notes のノート画面。">
</p>

- **即時整形 Markdown とリッチドキュメント：** `#`、`-`、`[]`、`>` や `/` メニューで素早く整形（`H1`–`H9`、リスト、ToDo、コールアウト、段組み、セル結合対応の表、カバー、プロパティ、目次、サブページ、リマインダー、カウントダウン、インラインコメント）。`@メンション`、`[[ウィキリンク]]`（バックリンク付き）、HTML・Feishu の貼り付け構造を保つ DocxXML に対応します。
- **スマートコードブロック：** シンタックスハイライトに加え、リアルタイムの GFM Markdown プレビュー（クリックでソース編集へ切替＆プレビュー表示切替）と完全な GFM インラインハイライトに対応。新規ブロック間で言語・折り返しの既定設定を記憶し、貼り付け時に言語を自動判定します。
- **手描き風注釈・オフライン数式＆図表：** 12 種のペン／蛍光ペン注釈と 7 色パレット（視差効果を減らす設定に配慮）、ライト／ダークテーマに自動追従するオフライン KaTeX 数式（`katex-rs`）とネイティブ Rust 製 Mermaid 図（`pele-rs`）。
- **執筆モード・Vim・ネイティブ校正：** 集中、タイプライター、段落フォーカス（`⌘⇧F`）、閲覧、スムーズキャレット、**Vim モード**（`⌘⇧J` / `Ctrl+Shift+J`：Normal/Insert/Visual、Flash ジャンプ、Which-Key、IME 自動オフ）、およびオプトインの macOS / Windows スペリング＆文法チェック。

### 無限ホワイトボード

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="図解やグラフ、写真、手書き風ラベル、フレーム、接続矢印、付箋を並べた Oh-My-Notes のホワイトボード。">
</p>

Excalidraw 互換ホワイトボードをノート内に埋め込むことも、excalidraw.com と互換性のある単独 `.excalidraw` ファイルとして保存することも可能です。図形、AutoShape、自動追従矢印、フリーハンド、付箋、フレーム、画像トリミング、投げ縄、塗りつぶし、レーザーポインター、スポイト、フローチャート操作、Mermaid→ボード変換、図形ライブラリを備え、GPUI + `vello_cpu` のハイブリッド描画で 10,000 個超の図形やピンチズームも滑らかに動作します。

### マルチビュー SQLite データベース

- **23 種類のフィールド型とフォルダデータベース：** ローカル `.sqlite` ファイルのほか任意のフォルダをそのままデータベースとして閲覧・編集可能。数式、ルックアップ、リレーション、進捗、評価、各セルが本物のノートになる**ノート列**、CSV インポートに対応します。
- **5 種類のネイティブビュー：** **グリッド**、**カンバン**、**カレンダー**、**ガントチャート**、**フォーム**が共通の **ViewConfig**（フィルタ、並び替え、グループ化、列集計、フィールド表示／順序、カンバン軸、カレンダー／ガントの日付とスケール、フォーム必須項目）を共有し、`omn table view` からもスクリプト設定できます。

### Web クリッパー

- **アプリ内クリッパー（`⌘⇧U` / `Ctrl+Shift+U`）：** Readability ベースで**本文（Article）**、**ページ全体（Full Page）**、**ブックマーク（Bookmark）**の 3 モードで抽出し、出典プロパティ（`source`、`clipped`、`author`、`published`、`site`、`tags`）を自動付与してリモート画像をローカル `.assets/` にキャッシュします。
- **CLI とディープリンク：** `omn clip <url>` で URL や標準入力の HTML をクリップ（`--mode`、`--in`、`--tag`、`--no-images`、`--kind doc|md`、`--html -` に対応）、または `ohmynotes://clip` 経由で外部ツールからページを引き渡せます。
- **ゼロビルドのブラウザ拡張機能：** [integrations/web-clipper/](../../integrations/web-clipper/README.md) の Manifest V3 拡張を Chrome、Edge、Brave、Arc、Firefox（`Alt+Shift+C`）にそのまま読み込み可能。バックグラウンド常駐なし・ローカル HTTP デーモンなし・テレメトリゼロ。

### 空間、外観、ライブラリ管理

- **空間、タブ、分割ペイン：** 色分けできるトップレベルの**空間**（`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`）と**グローバルお気に入り**、ピン留めタブ（`⌘T` / `⌘⇧T`）、ドラッグ調整可能な左右・上下分割、複数ウィンドウ、最前面固定、macOS クイックノート（`⌥ Space`）。
- **実フォルダと検索：** 紙束風のノートカード表示またはソート可能なリスト表示、取り消し可能なドラッグ移動、単独 `.md` のその場編集、全文検索（`⌘J`）、正規表現の検索・置換、保持期間を指定できるゴミ箱。
- **ネイティブグラス、テーマ、10 言語 UI：** macOS Liquid Glass / Vibrancy と Windows DWM 透過、4 テーマ（**Feishu**、**Craft**、**Notion**、**Obsidian**）、5 種の**紙の色調**、自動ダークモード（`⌃⌘D`）、ホットリロード対応カスタム CSS（[docs/THEMES.md](../../docs/THEMES.md)）、10 言語 UI（RTL アラビア語含む）、変更可能なショートカット（`⌘ /`）。
- **読み込み、書き出し、履歴：** **Obsidian**、**Logseq**、**iA Writer**、**Typora**、**SiYuan** および任意の Markdown フォルダからの非破壊インポート；Markdown、HTML、SVG、PDF、印刷への書き出し；自動ローカルスナップショット（最大 30 件）の差分比較・復元と `omn assets clean`。

## ダウンロード

| プラットフォーム | アーキテクチャ | パッケージ | 動作要件 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS：** 対応する `.dmg` を開き、**Oh My Notes** を「アプリケーション」へドラッグします（`.zip` にも同じ `.app` を同梱）。
- **Windows インストーラー（`-setup.exe`）：** ユーザー単位で導入され、`omn.exe` を自動で `PATH` に追加し、アンインストールしてもノートは消しません（SmartScreen が表示された場合は **詳細情報 → 実行**）。
- **Windows ポータブル版（`-portable.zip`）：** 展開して `oh_my_notes.exe` を実行すると、設定とキャッシュが同じ階層の `data/` に保存されます。

バイナリと `SHA256SUMS.txt` は [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases) で公開し、ソースビルドは [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md) にまとめています。初回起動時は書類フォルダ内に **Oh My Notes** フォルダとインタラクティブな **Getting started** ガイドを開き、既存ファイルには一切触れません。

## 同期とバックアップ

Oh-My-Notes に公式ホスト型クラウドはありません。同期方法は自由に選べます：

1. **組み込みクラウド同期（設定 › 同期）：** 自前の **S3 互換バケット**（S3、R2、MinIO、Aliyun OSS、B2）、**WebDAV**（Nextcloud、Nutstore、NAS）、**Google Drive**、**OneDrive**、**Dropbox** に対応。クライアント側暗号化、競合ポリシー、大量削除保護、自動同期、QR 設定移行を備えます。
2. **セルフホスト Cloudflare Worker：** 自身の Cloudflare アカウント（D1 + Durable Objects + 任意 R2）で E2EE とブロック単位履歴（`omn log`、`omn diff`、`omn blame`、`omn revert`）を備えたプライベート同期を運用可能。**設定 › 同期**、`omn sync deploy`、または [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) からデプロイできます（詳細：[cloud/selfhost/README.md](../../cloud/selfhost/README.md)）。
3. **Git ミラー＆フォルダ同期：** `omn sync mirror` で任意フォルダを Git にミラーリングするか、iCloud Drive・Syncthing・Git で実ファイルをそのまま同期できます。

## AI エージェントとの連携

同梱の `omn` CLI はデスクトップアプリと同じ `fdl_core` を共有し、アウトラインやブロックの読み書き（`--expect-rev`、`--dry-run`）、Web ページのクリップ（`omn clip`）、データベースビュー設定（`omn table view`）、ボード／コメント編集、アトミックな JS トランザクション（`omn run`）、stdio 経由の MCP サーバー（`omn mcp` / `omn mcp --app`）を提供します。変更は開いているウィンドウへ自動スナップショット付きで即座に反映され、テレメトリはゼロです。

1. **エージェントスキルを導入**（[skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md)、Node.js が必要）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # または -a codex；-a 省略で対話選択
   ```

2. **`omn` を `PATH` に追加：** macOS は **設定 › Agent › コマンドをインストール**（または `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`）、Windows はインストーラーが `omn.exe` を自動で追加します。
3. **確認：** `omn ls` で開いているフォルダ一覧を確認できます。エージェント自身による導入手順は [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md)（完全リファレンス：[skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)）を参照してください。

### Codex・Claude MCP プラグイン

`omn` および `omn_run` ツール（対応ホストではサイドパネルの MCP Apps も）を公開します：

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

詳細は [integrations/codex/README.md](../../integrations/codex/README.md) と [integrations/claude/README.md](../../integrations/claude/README.md)（Windows の `omn.exe` 設定を含む）をご覧ください。

## パフォーマンスとアーキテクチャ

**1,001,307 文字**・549 章の混在ドキュメントで 100 回連続操作した際のフレーム処理時間（120 Hz 予算：`8.3 ms`）：

| 操作 | P50 | P95 |
|---|---:|---:|
| 入力 | **5.06 ms** | 5.78 ms |
| Backspace | **4.99 ms** | 5.55 ms |
| スクロール | **2.08 ms** | 4.14 ms |

**フットプリント：** macOS パッケージ約 18 MB · Windows インストーラー約 14 MB · 純ネイティブ Rust + GPUI（Electron・WebView・常駐デーモンなし）。

<sub>測定環境：Apple M5 Pro / 48 GiB、macOS 26.5、リリースビルド。再現スクリプト、メモリ割り当て予算ゲート（`tools/perf/check_core_budget.py`）、5 シナリオ GUI ベンチマーク（`tools/perf/oh_my_notes_bench.py`）：[docs/PERFORMANCE.md](../../docs/PERFORMANCE.md)。</sub>

### ワークスペースの Crate 構成

| Crate | パス | 役割 |
|---|---|---|
| `oh_my_notes` | `.` | デスクトップ GPUI アプリ（`omn` シンボリックリンク／`--cli` で CLI も兼任） |
| `fdl_core` | `crates/core` | GPUI 非依存のドキュメント・Markdown/DocxXML・SQLite データベース・ボード・Mermaid・Web クリッパー・同期コア |
| `oh_my_notes_cli` | `crates/cli` | スタンドアロン `omn` CLI、JS スクリプト実行環境、MCP サーバー |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows コンソール用シム（`omn.exe` として同梱） |

## ロードマップ

- [x] リッチドキュメント、即時 Markdown、スマートコードブロック（リアルタイム Markdown プレビュー、GFM ハイライト、既定設定の記憶、言語自動判定）、12 種の手描き風注釈、オフライン KaTeX＆Mermaid
- [x] 埋め込み＆単独 Excalidraw ホワイトボード（`vello_cpu` で 10,000+ 図形に対応）
- [x] マルチビュー SQLite データベース＆フォルダデータベース（23 フィールド型；グリッド、カンバン、カレンダー、ガントチャート、フォーム、共通 ViewConfig＆`omn table view`）
- [x] Web クリッパー（アプリ内ダイアログ、Readability 抽出、ローカル画像キャッシュ、`omn clip`、`ohmynotes://clip`、ゼロビルド MV3 拡張）
- [x] カラー空間、グローバルお気に入り、複数ウィンドウ、タブ、分割ペイン、執筆＆Vim モード、OS ネイティブスペル＆文法チェック
- [x] ネイティブ Liquid Glass、4 テーマ、5 種の紙の色調、ライブ CSS、10 言語 UI、非破壊インポート（Obsidian、Logseq、SiYuan、Typora、iA Writer）
- [x] `omn` CLI、アトミック JS トランザクション、エージェントスキル、Codex / Claude MCP プラグイン
- [x] セルフホスト同期（S3、WebDAV、Google Drive、OneDrive、Dropbox、Cloudflare Worker E2EE、Git ミラー）
- [x] 4 つのネイティブデスクトップターゲット：macOS Apple Silicon、macOS Intel、Windows x64、Windows ARM64

## コントリビュート

不具合報告や機能要望は [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) へお寄せください。ビルド手順、テスト階層、静的チェックゲート（`python3 scripts/lint.py`）、開発規約は [CONTRIBUTING.md](../../CONTRIBUTING.md) と [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md) にまとめています。すべてのコントリビューター：[Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## ライセンス

ソースコードは [MIT](../../LICENSE) ライセンスで提供されます。同梱アイコンの `assets/icons/`（MIT）および `assets/editor-icons/`（MIT / Lucide ISC）は元のライセンスを保持します。**Oh-My-Notes** の名称とアプリアイコンは MIT ライセンスの対象外であり、フォーク時は差し替える必要があります。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
