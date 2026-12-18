<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes アイコン">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>ローカルファーストで高速な、実ファイルベースのデスクトップノート。</b><br>
  macOS と Windows 向けに Rust + GPUI でネイティブ描画。リッチな Markdown、手描き風注釈、オフライン数式と Mermaid 図、Excalidraw ホワイトボード、SQLite データベース、カラー空間、AI エージェント連携をひとつに。無料・オープンソース・テレメトリゼロ。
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
> Oh-My-Notes は現在 **ベータ版** として活発に開発されています。不具合報告やアイデアは [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) へお寄せください。現在はレビュー効率のため、PR よりもまず issue での相談を推奨しています。

## Oh-My-Notes を選ぶ理由

- **ロックインのない実ファイル管理。** サイドバーのフォルダはすべてディスク上の本物のディレクトリです。Markdown は `.md`、リッチドキュメントは `.xml`、ボードは `.excalidraw`、データベースは `.sqlite`。Obsidian や VS Code、Git と同じフォルダをそのまま共有できます。
- **ネイティブ 120 Hz の GPU 描画。** UI 全体を Rust と [GPUI](https://www.gpui.rs/) で直接 GPU 描画し、Electron も WebView ラッパーも使いません。100 万文字のドキュメントでも入力処理は中央値 `5.06 ms/フレーム`（120 Hz の `8.3 ms` 予算内）です。
- **空間（Spaces）、タブ、分割ペイン。** トップレベルフォルダを色分けされた**空間**として整理し、**グローバルお気に入り**、ブラウザ風のタブ、左右・上下の自由な分割ペイン、複数ウィンドウ、集中・タイプライター・閲覧・**Vim** モードを行き来できます。
- **書く・注釈する・描く・集計するをひとつに。** 即時整形 Markdown、12 種の手描き風テキスト注釈、オフライン KaTeX 数式と Mermaid 図、埋め込み Excalidraw ホワイトボード、SQLite データベースを単一の軽量バイナリに統合。
- **既定で完全プライベート・テレメトリゼロ。** アカウント不要、公式ホスト型クラウドなし、クラッシュログはローカル保存のみ。更新確認・セルフホスト同期・フォント取得も明示的に設定しない限り通信しません。

## 機能

### 書く・注釈する

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="見出し、図版、ネイティブ描画のインラインおよびブロック KaTeX 数式を含む Oh-My-Notes のノート画面。">
</p>

- **即時整形 Markdown とリッチドキュメント：** `#`、`-`、`[]`、`>` で入力と同時に整形でき、`/` メニューから見出し（`H1`–`H9`）、リスト、ToDo、引用、コールアウト、段組み、セル結合対応の表、シンタックスハイライト付きコード、カバー、ドキュメントプロパティ、目次、サブページ、リマインダー、カウントダウン、インラインコメントを挿入可能。`@メンション` と `[[ウィキリンク]]` はバックリンク付きで機能し、HTML や DocxXML からの貼り付け構造も維持します。
- **12 種の手描き風テキスト注釈：** 波線、丸囲み、蛍光ペン、手描き下線、直線、点線下線、二重下線、手描き取り消し線、バツ印、矢印、括弧、枠線の 12 種を 7 色で描画でき、視差効果を減らす設定に配慮したアニメーション付きです。
- **オフライン KaTeX 数式と Mermaid 図：** インライン／ブロック LaTeX 数式（`katex-rs`）とネイティブ Rust 製 Mermaid レンダラ（`pele-rs`）により完全オフラインで描画し、ライト／ダークの配色に自動追従します。
- **執筆モード・Vim モード・ネイティブ校正：** 集中モード、タイプライターモード、段落フォーカス（`⌘⇧F`）、閲覧モード、スムーズキャレット、本文のみズームに対応。`⌘⇧J`（Windows は `Ctrl+Shift+J`）で **Vim モード**（Normal/Insert/Visual、ブロックカーソル、Flash ジャンプ、Which-Key ガイド、Normal 復帰時の IME 自動オフ）を切り替えられます。オプトインの **macOS / Windows ネイティブスペル＆文法チェック** も搭載。

### 無限ホワイトボードに描く

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="図解やグラフ、写真、手書き風ラベル、フレーム、接続矢印、付箋を並べた Oh-My-Notes のホワイトボード。">
</p>

Excalidraw 互換ホワイトボードをノート内に埋め込むことも、excalidraw.com で開ける単独 `.excalidraw` ファイルとして保存することも可能です。図形、AutoShape、自動追従矢印、フリーハンド、テキスト、付箋、フレーム、画像とトリミング、投げ縄、バケツ塗りつぶし、レーザーポインター、スポイト、フローチャート操作、Mermaid からボードへの変換、図形ライブラリを備え、GPUI + `vello_cpu` のハイブリッド描画で 10,000 個超の図形でも滑らかに動作します。

### 空間、タブ、分割ペインと本物のフォルダ

- **カラー空間とグローバルお気に入り：** トップレベルフォルダごとにアクセントカラー・濃淡・アイコン／絵文字を設定でき、`⌃⌘1`–`⌃⌘9`（macOS）または `Alt+1`–`Alt+9`（Windows）で瞬時に切替。空間をまたいで**グローバルお気に入り**を固定できます。
- **タブ、分割、複数ウィンドウ：** ピン留めタブ（`⌘T`、`⌘⇧T`、`⌘1`–`⌘9`）、ドラッグ調整可能な左右・上下の分割ペイン、複数ウィンドウ、最前面固定（Always-on-Top）、macOS グローバルクイックノート（`⌥ Space`）に対応。
- **実フォルダの閲覧と検索：** 紙束風のカード表示とソート可能なリスト表示、取り消し可能なドラッグ移動、単独 `.md` ファイルのその場編集、`⌘J` 全文検索、正規表現の検索・置換、保持日数を指定できるゴミ箱を備えます。

### 構造化 SQLite データベース

ローカルの `.sqlite` データベースに加え、任意のフォルダをそのまま**フォルダデータベース**として開けます。**23 種類のフィールド型**（テキスト、単一／複数選択、ユーザー、日付、添付ファイル、数値、チェックボックス、URL、数式、ルックアップ、自動番号、電話、メール、場所、バーコード、進捗、通貨、評価、リレーション、作成／更新日時、そして各セルが本物のノートになる**ノート列**）とフィルタ・並び替え・グループ化・集計・CSV 読み込みに対応します。

### ネイティブグラス、テーマ、10 言語 UI

- **Liquid Glass と半透明ウィンドウ：** macOS の Liquid Glass / Vibrancy と Windows DWM マテリアルに対応し、透明度スライダーとアプリ全体の透過切替を備えます（フルスクリーン時は自動で不透明化）。
- **テーマ・ペーパー色調・カスタム CSS：** 4 種の組み込みテーマ（**Feishu**、**Craft**、**Notion**、**Obsidian**）、5 種の**紙色プリセット**（**デフォルト**、**ウォーム**、**セピア**、**セージ**、**スレート**）、自動ダークモード（`⌃⌘D`）、UI／本文／コードのフォント指定、ホットリロード対応カスタム CSS（[docs/THEMES.md](../../docs/THEMES.md)）を利用できます。
- **10 言語 UI とキー変更：** 英語、簡体字中国語、繁体字中国語、日本語、韓国語、フランス語、スペイン語、アラビア語（完全 RTL・文字連結対応）、トルコ語、ベトナム語。`⌘ /`（Windows は `Ctrl + /`）ですべてのショートカットを確認・再割り当て・解除できます。

### 読み込み、書き出し、バージョン履歴

- **非破壊インポート：** **ファイル › 他のアプリから読み込む…** で本機の **Obsidian**（`[[ウィキリンク]]` を維持）、**Logseq**、**iA Writer**、**Typora**、**SiYuan**（データベースをデータテーブルに変換）および任意の Markdown フォルダを元ファイルを変更せずに取り込めます。
- **書き出し：** Markdown、HTML、SVG（ボード）、PDF、直接印刷に対応。
- **ローカルバージョン履歴と整理：** 保存ごとに自動スナップショット（既定 20 件、最大 30 件）を保持し、差分表示・名前付け・ワンクリック復元が可能。未使用添付ファイルのクリーンアップも設定や `omn assets clean` から行えます。

## ダウンロード

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="macOS 版をダウンロード（Apple Silicon・Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Windows 版をダウンロード（x64・ARM64）"></a>
</p>

| プラットフォーム | アーキテクチャ | パッケージ | 動作要件 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13 以降 |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13 以降 |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809) 以降 |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS（Apple Silicon・Intel）：** 対応する `.dmg` を開き、**Oh My Notes** を「アプリケーション」へドラッグして起動します（`.zip` も同じ `.app` バンドルです）。
- **Windows（`x64`・`ARM64` インストーラー）：** `-setup.exe` を実行します。既定では現在のユーザーのみにインストールされ、`omn.exe` を `PATH` に追加し、アンインストールしてもノートは削除されません。初回に SmartScreen が出た場合は **詳細情報 → 実行** を選んでください。
- **Windows（`x64`・`ARM64` ポータブル版）：** `-portable.zip` を展開して `oh_my_notes.exe` を実行します。設定やログは同じ階層の `data/` に保存されます。

すべてのリリースと `SHA256SUMS.txt` は [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases) で公開しています。ソースからのビルドは [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md) を参照してください。

初回起動時は書類フォルダ内の **Oh My Notes** フォルダにインタラクティブな **Getting started** ガイドを開きます（既存ノートは上書きされません）。

## 同期とバックアップ

Oh-My-Notes は公式ホスト型クラウドを持ちません。同期先はすべて自分で選べます。

1. **組み込みクラウドストレージ同期（設定 › 同期）：** **S3 互換バケット**（AWS S3、Cloudflare R2、MinIO、OSS、Backblaze B2）、**WebDAV**（Nextcloud、Nutstore、NAS）、**Google Drive**、**OneDrive**、**Dropbox** に対応。クライアント側暗号化、競合解決ポリシー、大量削除保護、自動同期間隔、QR コードによる設定移行を備えます。
2. **セルフホスト Cloudflare Worker：** 自分の Cloudflare アカウント上（D1 + Durable Objects + 任意 R2）にリアルタイム同期サーバーを構築でき、エンドツーエンド暗号化（E2EE）とブロック単位の履歴管理（`omn log`、`omn diff`、`omn blame`、`omn revert`）が使えます。アプリ内デプロイ、`omn sync deploy`、または [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) ボタンから導入可能。詳細：[cloud/selfhost/README.md](../../cloud/selfhost/README.md)。
3. **Git ミラー＆フォルダ同期：** `omn sync mirror` による Git 同期や、iCloud Drive・Syncthing・Git による実ファイル同期もそのまま利用できます。

## AI エージェントとの連携

同梱の `omn` CLI はアプリ本体と同じ `fdl_core` エンジンでライブラリを読み書きします。アウトラインやブロックの取得、`--expect-rev` による楽観ロックと `--dry-run` 差分表示、移動時のリンク自動書き換え、データベース／ボード／コメント操作、`omn run` によるトランザクション JS スクリプト、さらに MCP stdio サーバー（`omn mcp` / `omn mcp --app`）を備え、テレメトリは一切送信しません。

1. **スキルを導入**（[skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md)、Node.js が必要）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # または -a codex
   ```

2. **`omn` を `PATH` に通す：** macOS は **設定 › Agent › コマンドをインストール**（`~/.local/bin` へリンク）、Windows はインストーラーが自動で `PATH` に追加します。
3. **確認：** `omn ls` で現在開いているフォルダ一覧が表示されます。詳細：[docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md)、[skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)。

### Codex・Claude MCP プラグイン

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

詳細は [integrations/codex/README.md](../../integrations/codex/README.md) と [integrations/claude/README.md](../../integrations/claude/README.md) をご覧ください。

## パフォーマンスとアーキテクチャ

**1,001,307 文字**・549 章の混在ドキュメントで 100 回連続操作した際のフレーム処理時間：

| 操作 | P50 | P95 |
|---|---:|---:|
| 入力 | **5.06 ms** | 5.78 ms |
| Backspace | **4.99 ms** | 5.55 ms |
| スクロール | **2.08 ms** | 4.14 ms |

120 Hz ディスプレイの 1 フレーム予算は `8.3 ms` です。100 万文字のドキュメントでも P95 に余裕があります。

| 項目 | 値 |
|---|---|
| macOS パッケージ | 約 18 MB |
| Windows インストーラー | 約 14 MB |
| ランタイム | 純ネイティブ Rust + GPUI — Electron・WebView ラッパー・常駐サービスなし |

<sub>測定環境：Apple M5 Pro / 48 GiB、macOS 26.5、リリースビルド。再現手順と自動ベンチマークは [docs/PERFORMANCE.md](../../docs/PERFORMANCE.md)。</sub>

| Crate | パス | 役割 |
|---|---|---|
| `oh_my_notes` | `.` | デスクトップ GPUI アプリ（`omn` シンボリックリンク／`--cli` で CLI も兼任） |
| `fdl_core` | `crates/core` | GPUI 非依存のドキュメント・Markdown/DocxXML・SQLite・ボード・Mermaid・同期コア |
| `oh_my_notes_cli` | `crates/cli` | スタンドアロン `omn` CLI、JS スクリプト実行環境、MCP サーバー |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows コンソール用シム（`omn.exe` として同梱） |

## ロードマップ

- [x] リッチドキュメント＆その場 Markdown 編集（見出し、コールアウト、表、段組み、コード、プロパティ、コメント、バックリンク）
- [x] 12 種の手描き風テキスト注釈、オフライン KaTeX 数式、ネイティブ Rust Mermaid 図
- [x] 埋め込み＆単独 Excalidraw ホワイトボード（`vello_cpu` で 10,000+ 図形に対応）
- [x] カラー空間、グローバルお気に入り、複数ウィンドウ、タブ、左右・上下分割ペイン
- [x] SQLite データベース（23 種のフィールド、グリッド表示、フォルダデータベース）
- [x] 執筆モード（集中、タイプライター、段落フォーカス、閲覧）、Vim モード、OS ネイティブスペル＆文法チェック
- [x] ネイティブ Liquid Glass、4 テーマ、5 紙色プリセット、カスタム CSS、10 言語 UI
- [x] Obsidian、Logseq、SiYuan、Typora、iA Writer、任意 Markdown フォルダからのインポート
- [x] `omn` CLI、トランザクション JS スクリプト、エージェントスキル、Codex / Claude MCP プラグイン
- [x] セルフホスト同期（S3、WebDAV、Google Drive、OneDrive、Dropbox、Cloudflare Worker E2EE、Git ミラー）
- [x] 4 つの公式デスクトップターゲット：macOS Apple Silicon、macOS Intel、Windows x64、Windows ARM64
- [ ] 追加データベースビュー（カンバン、カレンダー、ガント、フォーム）
- [ ] Web クリッパー

## コントリビュート

不具合報告や提案は [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) へどうぞ。ビルド手順や規約は [CONTRIBUTING.md](../../CONTRIBUTING.md) と [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md)、コントリビューター一覧は [Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors) をご覧ください。

## ライセンス

ソースコードは [MIT](../../LICENSE) ライセンスで提供されます。

**Oh-My-Notes** の名称とアプリアイコンは MIT ライセンスの対象外です。フォーク時は差し替えてください。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
