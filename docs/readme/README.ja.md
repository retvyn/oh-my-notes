<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Oh-My-Notes アイコン">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>ローカルファーストで高速な、実ファイルベースのクロスプラットフォームノート。</b><br>
  macOS と Windows 向けのネイティブ Rust + GPUI ワークスペースに加え、同じ Rust コアで動く軽量な Android スマートフォン／タブレット版を提供。リッチな Markdown、手描き風注釈、Excalidraw ホワイトボード、マルチビュー SQLite データベース、Web クリッパー、AI エージェント連携をひとつに。無料・オープンソース・テレメトリゼロ。
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · 日本語 · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="最新リリース"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="CI ステータス"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64%20%7C%20Android%20arm64--v8a%20%26%20Universal-lightgrey" alt="macOS arm64 と Intel、Windows x64 と ARM64、Android arm64-v8a と Universal">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Rust と GPUI で構築">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="MIT ライセンス"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="macOS 版をダウンロード（Apple Silicon・Intel）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Windows 版をダウンロード（x64・ARM64）"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-android.svg" height="54" alt="Android 版をダウンロード（arm64-v8a・Universal）"></a>
</p>

<p align="center">
  <a href="#ダウンロード"><b>ダウンロード</b></a> ·
  <a href="#機能">機能</a> ·
  <a href="#同期とバックアップ">同期</a> ·
  <a href="#ai-エージェントとの連携">AI エージェント</a> ·
  <a href="#パフォーマンスとアーキテクチャ">パフォーマンス</a> ·
  <a href="#コントリビュート">コントリビュート</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="半透明のサイドバーにフォルダが並び、フォルダ一覧にカバー付きノートカードの束を表示した Oh-My-Notes のデスクトップ画面。">
</p>

> [!NOTE]
> Oh-My-Notes は現在 **ベータ版** として急速に進化しています。不具合報告やアイデアは、事前の相談なくプルリクエストを送る代わりに [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) へお寄せください。

## Oh-My-Notes を選ぶ理由

- **ロックインのない実ファイル管理。** すべてのフォルダはディスク上の本物のディレクトリ（`.md`、`.mdz`、`.xml`、`.excalidraw`、`.sqlite`）。既存フォルダをそのまま開き、Obsidian・VS Code・Git と共存できます。
- **ネイティブ 120 Hz の GPU 速度。** Electron や WebView を使わず Rust + [GPUI](https://www.gpui.rs/) で直接描画。100 万文字のノートでも入力 P50 は `5.06 ms`/フレーム（120 Hz 予算 `8.3 ms` 以内）です。
- **既定でプライベート・テレメトリゼロ。** アカウント不要・公式クラウドなし・クラッシュログはローカル保存のみ。XChaCha20-Poly1305 によるドキュメント／フォルダ暗号化を備え、セルフホスト同期・AI リライト・フォント取得は明示的に有効化するまで通信しません。GitHub Releases からのアプリ内アップデートも設定でオン／オフでき、ユーザーの操作なしで自動再起動することはありません。

## 機能

### 書く・注釈する・コードを書く

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="見出し、図版、ネイティブ描画のインラインおよびブロック KaTeX 数式を含む Oh-My-Notes のノート画面。">
</p>

- **即時整形 Markdown とリッチドキュメント：** インラインの `#`、`-`、`[]`、`>` や `/` メニューで素早く整形（`H1`–`H9`、リスト、ToDo、コールアウト、段組み、セル結合対応の表、カバー、プロパティ、目次、サブページ、リマインダー、カウントダウン、インラインコメント）。`@メンション`、`[[ウィキリンク]]`（バックリンク付き）、**`![[ページ]]` 埋め込みドキュメント**（カード／インラインプレビュー編集・循環参照保護）、**横並びマルチ画像＆非破壊画像注釈**、**書式コピー（フォーマットペインター）**、**マルチカーソル編集**（`⌘D` / `Ctrl+D`、`⌥+クリック`）、HTML・Feishu の貼り付け構造を保つ DocxXML に対応します。
- **スマートコードブロック：** シンタックスハイライト、完全な GFM インラインハイライト、Markdown コードブロックのレンダリング済みプレビューと生ソースのその場切替、折り返し無効ブロックでの横スクロール選択＆全文コピーに対応。新規ブロックの既定言語・折り返し設定を記憶し、貼り付け時に言語を自動判定します。
- **手描き風注釈・オフライン数式＆図表：** 12 種のペン／蛍光ペン注釈と 7 色パレット（視差効果を減らす設定に配慮）、ライト／ダークテーマに自動追従するオフライン KaTeX 数式（`katex-rs`）とネイティブ Rust 製 Mermaid 図（`pele-rs`）。
- **執筆モード・Vim・校正＆オプトイン AI リライト：** 集中、タイプライター、段落フォーカス（`⌘⇧F`）、閲覧、スムーズキャレット、**Vim モード**（`⌘⇧J` / `Ctrl+Shift+J`：Normal/Insert/Visual、Flash ジャンプ、Which-Key、IME 自動オフ）、オプトインの macOS / Windows スペリング＆文法チェック、そしてオプトインの**アプリ内 AI インラインリライト**（OpenAI / Anthropic / Gemini / Ollama 対応・BYOK・インライン差分確認＆1 ステップ Undo・既定オフ）。

### 無限ホワイトボード

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="図解やグラフ、写真、手書き風ラベル、フレーム、接続矢印、付箋を並べた Oh-My-Notes のホワイトボード。">
</p>

Excalidraw 互換ホワイトボードをノート内に埋め込むことも、excalidraw.com と互換性のある単独 `.excalidraw` ファイルとして保存することも可能です。**Heptabase 風ノートカード**（ノートをキャンバスへ配置・矢印で接続・自動整列・スライドドロワーでリアルタイム編集・選択テキストをカードとして抽出）に加え、図形、AutoShape、自動追従矢印、フリーハンド、付箋、フレーム、画像トリミング、投げ縄、塗りつぶし、レーザーポインター、スポイト、フローチャート操作、Mermaid→ボード変換、図形ライブラリを備え、GPUI + `vello_cpu` のハイブリッド描画で 10,000 個超の図形やピンチズームも滑らかに動作します。

### マルチビュー SQLite データベース

- **23 種類のフィールド型・レコード本文エディタ＆子データベース埋め込み：** ローカル `.sqlite` ファイルのほか任意のフォルダをそのままデータベースとして閲覧・編集可能。数式、ルックアップ、リレーション、進捗、評価、各セルが本物のノートになる**ノート列**、**レコード詳細ドロワー内の本文エディタ**、**ノート内への子データベース埋め込み**、CSV インポートに対応します。
- **5 種類のネイティブビュー：** **グリッド**、**カンバン**、**カレンダー**、**ガントチャート**、**フォーム**が共通の **ViewConfig**（フィルタ、並び替え、グループ化、列集計、フィールド表示／順序、ビューレイアウト）を共有し、`omn table view` からもスクリプト設定できます。

### Web クリッパー

- **アプリ内クリッパー（`⌘⇧U` / `Ctrl+Shift+U`）：** Readability ベースで**本文（Article）**、**ページ全体（Full Page）**、**ブックマーク（Bookmark）**の 3 モードで抽出し、出典プロパティ（`source`、`clipped`、`author`、`published`、`site`、`tags`）を自動付与してリモート画像をローカル `.assets/` にキャッシュします。
- **CLI とディープリンク：** `omn clip <url>` で URL や標準入力の HTML をクリップ（`--mode`、`--in`、`--tag`、`--no-images`、`--kind doc|md`、`--html -`）、または `ohmynotes://clip` 経由で外部ツールからページを引き渡せます。
- **ゼロビルドのブラウザ拡張機能：** [integrations/web-clipper/](../../integrations/web-clipper/README.md) の Manifest V3 拡張を Chrome、Edge、Brave、Arc、Firefox（`Alt+Shift+C`）にそのまま読み込み可能。バックグラウンド常駐なし・ローカル HTTP デーモンなし・テレメトリゼロ。

### 空間、外観、ライブラリ管理

- **空間、タブ、アウトライン、読書位置：** 色分けできる**空間**（`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`）と**グローバルお気に入り**、ピン留めタブ（`⌘T` / `⌘⇧T`）、ドラッグ調整可能な左右・上下分割、複数ウィンドウ、最前面固定、macOS クイックノート（`⌥ Space`）、デスクトップおよび Android での**ドキュメントごとの読書位置の自動復元**（初回オープン時は確実に先頭から開始し、段階読み込みする大規模 Markdown でも正確に復元）、さらに十分な幅があるときは既定で本文横に展開し、狭いウィンドウや分割ペインでは本文を遮らないよう自動で折りたためる（必要時のみフロート表示）**ドキュメントアウトライン**（開閉記憶および「前回と同じ / 展開して開く / 折りたたんで開く」のグローバル設定に対応）。
- **実フォルダ・検索・保護機能：** 紙束風のノートカード表示またはソート可能なリスト表示、取り消し可能なドラッグ移動、単独 `.md`／`.mdz` のその場編集、現在の空間に絞った全文検索（`⌘J`）とサイドバー連動表示、正規表現の検索・置換、**ドキュメント／フォルダのロック**（OS 読み取り専用保護付き）、**XChaCha20-Poly1305 ドキュメント／フォルダ暗号化**（ロック中は検索・プレビューから除外、アイドル自動ロック対応）、保持期間を指定できるゴミ箱。
- **ネイティブグラス、雰囲気テーマ、10 言語 UI：** macOS Liquid Glass / Vibrancy と Windows DWM 透過、デスクトップと Android 共通の 6 種の**ワークスペース雰囲気**（**陽だまりの草原**、**青嵐の朝霧**、**温かみのある紙**、**クリアスタジオ**、**オブシディアンナイト**、**星夜の稜線**、実写風景背景対応）、4 種のドキュメントテーマ（**Feishu**、**Craft**、**Notion**、**Obsidian**）、5 種の**紙の色調**、自動ダークモード（`⌃⌘D`）、ホットリロード対応カスタム CSS（[docs/THEMES.md](../../docs/THEMES.md)）、10 言語 UI（RTL アラビア語含む）、変更可能なショートカット（`⌘ /`）。
- **読み込み、書き出し、履歴：** **Obsidian**、**Logseq**、**iA Writer**、**Typora**、**SiYuan** および任意の Markdown フォルダからの非破壊インポート；**Word（`.docx`）**、**EPUB（`.epub`）**、自己完結型 **`.mdz`** アーカイブ、Markdown、HTML、SVG、PDF、印刷への書き出し；保持期間を設定できる自動ローカルスナップショット（既定は無期限保存）に加え、設定したストレージバックエンド優先のバージョン履歴（オフライン用ローカル保持件数・アップロード後の自動整理・差分比較／復元／リネーム対応）と `omn assets clean`。

## ダウンロード

| プラットフォーム | アーキテクチャ | パッケージ（`oh-my-notes-<version>-*`） | 動作要件 |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `macos-arm64.dmg` · `macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `macos-x86_64.dmg` · `macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `windows-x64-setup.exe` · `windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `windows-arm64-setup.exe` · `windows-arm64-portable.zip` | Windows 10/11 ARM64 |
| **Android** | `arm64-v8a`（推奨） | `android-arm64-v8a.apk` | Android 8.0+ (API 26+) |
| **Android** | Universal（`arm64-v8a`・`armeabi-v7a`・`x86_64`） | `android-universal.apk` | Android 8.0+ (API 26+) |

- **macOS：** 対応する `.dmg` を開き、**Oh My Notes** を「アプリケーション」へドラッグします（`.zip` にも同じ `.app` を同梱）。
- **Windows インストーラー（`-setup.exe`）：** ユーザー単位で導入され、`omn.exe` を自動で `PATH` に追加し、アンインストールしてもノートは消しません（SmartScreen が表示された場合は **詳細情報 → 実行**）。
- **Windows ポータブル版（`-portable.zip`）：** 展開して `oh_my_notes.exe` を実行すると、設定とキャッシュが同じ階層の `data/` に保存されます。
- **Android（`.apk`）：** 最新の 64 ビット ARM スマートフォン／タブレットには軽量な `android-arm64-v8a.apk`（約 8.7 MB）、32 ビット ARM や `x86_64` 端末・エミュレータには `android-universal.apk`（約 21 MB）をご利用ください。同じ `fdl_core` Rust コアで動作し、縦横自動レイアウト、立体ポケット風フォルダカード、GPU 加速セグメントコントロール、慣性ドラッグ対応ボトムシート＆エッジスワイプドロワー、LIFO 戻る／Escape スタック、ダーク対応 120 Hz キャンバスホワイトボード、デスクトップ固有メタデータを保持するリッチノート編集、SQLite データベース、WebDAV/S3/Cloudflare 同期、ローカル Zip64 バックアップを備えます。

バイナリと `SHA256SUMS.txt` は [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases) で公開しています。デスクトップ版（macOS `.app`、Windows インストーラー版／ポータブル版）は GitHub Releases からの SHA-256 検証付き**アプリ内セルフアップデート**に対応し、設定（`設定 › このアプリについて` / `設定 › ネットワークとプライバシー`）で**自動アップデート**を切り替えられます。ダウンロード完了後は開いているドキュメントを保存してから手動で**再起動してアップデート**をクリックするまで待機し、自動再起動しません。初回起動時は書類フォルダ内に **Oh My Notes** フォルダとインタラクティブな **Getting started** ガイドを開き、既存ファイルには一切触れません。

## 同期とバックアップ

同期とバックアップの方法を自由に選べます（公式ホスト型クラウドなし）：

1. **組み込みクラウド同期（設定 › 同期とバックアップ）：** 自前の **S3 互換バケット**（S3、R2、MinIO、Aliyun OSS、B2）、**WebDAV**（Nextcloud、Nutstore、NAS）、**Google Drive**（マイドライブ、共有ドライブ、非表示の `appDataFolder` に対応；リモートフォルダの閲覧・作成や共有ドライブ／フォルダのリンク・ID 貼り付けが可能）、**OneDrive**、**Dropbox** に対応。ノンブロッキングなバックグラウンド同期（途中キャンセル＆進捗表示対応）、O(変更数) の 1 リクエスト差分カーソル同期（Google Drive `/changes`、OneDrive `/delta`、Dropbox カーソル、WebDAV RFC 6578 `sync-collection`）、6 並列転送とドキュメント優先のフォルダ単位ストリーミング同期、数百 MB〜GB 級の大容量添付ファイル向けの定数メモリ・エンドツーエンド・バイトストリーム転送＆チャンク E2EE（S3 マルチパートアップロードおよび TLS `close_notify`/EOF 時の新規接続リトライ対応）、`If-Match` 条件付きバージョン衝突検証、アップロード整合性＆バックエンドネイティブハッシュ照合（S3 マルチパート ETag・OneDrive `quickXorHash` 対応、ハッシュ未提供時は制御付きストリーム検証へフォールバック）、iCloud プレースホルダー＆SQLite WAL 一貫スナップショット保護、デスクトップ／CLI 共通スペース紐付け、Android の定期・保存時自動同期とリモート履歴復元、ストレージバックエンド優先のバージョン履歴（ローカル自動整理＋オフラインフォールバック）、競合ポリシー、大量削除保護、QR 設定移行を備えます。
2. **ローカル完全バックアップ（設定 › 同期とバックアップ）：** すべてのノート空間と機密情報を含まないアプリ設定をアトミックな Zip64 スナップショットとして任意のローカルフォルダへ保存（リモート構成不要で iCloud Drive、ローカルマウント済み OneDrive、NAS に最適）。スケジュール自動バックアップ、最大バックアップ数の設定（既定は無制限、上限超過時は最古のアーカイブを自動削除）、さらに**バックアップ管理**から復元前セーフティスナップショットと別端末間のパス再配置付きで安全に復元・削除できます。
3. **セルフホスト Cloudflare Worker：** 自身の Cloudflare アカウント（D1 + Durable Objects + 任意 R2）で E2EE とブロック単位履歴（`omn log`、`omn diff`、`omn blame`、`omn revert`）を備えたプライベート同期を運用可能。**設定 › 同期とバックアップ**、`omn sync deploy`、または [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) からデプロイできます（詳細：[cloud/selfhost/README.md](../../cloud/selfhost/README.md)）。
4. **Git ミラー＆フォルダ同期：** `omn sync mirror` で任意フォルダを Git にミラーリングするか、iCloud Drive・Syncthing・Git で実ファイルをそのまま同期できます。

## AI エージェントとの連携

同梱の `omn` CLI はデスクトップアプリと同じ `fdl_core` を共有し、アウトラインやブロックの読み書き（`--expect-rev`、`--dry-run`）、Web クリップ、データベースビュー、ボード／コメント編集、アトミックな JS トランザクション（`omn run`）、stdio 経由の MCP サーバー（`omn mcp`）を提供。変更は自動スナップショット付きで開いているウィンドウへ即座に反映されます。

1. **エージェントスキルを導入**（[skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md)、Node.js が必要）：

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # または -a codex；-a 省略で対話選択
   ```

2. **`omn` を `PATH` に追加：** macOS は **設定 › Agent › コマンドをインストール**（または `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`）、Windows はインストーラーが `omn.exe` を自動で追加します。
3. **確認：** `omn ls` で開いているフォルダ一覧を確認できます。エージェント自身による導入手順は [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md)（完全リファレンス：[skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)）を参照してください。

### Codex・Claude MCP プラグイン

`omn` および `omn_run` の stdio MCP ツールを Codex と Claude に直接公開します：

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

**フットプリント：** macOS `arm64` DMG 約 26 MB · Windows `x64` インストーラー約 27 MB · Android `arm64-v8a` APK 約 8.7 MB · 常駐デーモンなし。

**コアエンジンと検証：** ゼロアロケーション SIMD 検索（1.35 MB 文書で約 0.09–0.11 ms、CJK 26× / ASCII 5× 高速化）、Myers 差分（最大 35× 高速化）、単一ブロックのマーク切替（1,000× 超高速化）、パス／シンボリックリンク安全隔離と SQLite WAL サイドカー整理を備えた約 1.3 GB/s のローカル Zip64 バックアップ、上限付き XML 深度・表スパン解析、非ブロッキング MCP 標準入力隔離と固定ライブラリ保護、デスクトップの署名済み更新・外部リンク／アプリバンドル保護、厳格な CSP と許可リスト方式の Android WebView XSS/SVG サニタイズ・オリジン隔離配信・競合安全な編集／バージョン復元に加え、**115 件の Z3 形式的不変条件証明**（`formal/z3/verify.sh`）、べき等性＆不具合履歴プロパティテスト、15 の静的衛生ゲート（`python3 scripts/lint.py`）を備えます。

<sub>測定環境：Apple M5 Pro / 48 GiB、macOS 26.5、リリースビルド。決定論的コア割り当て・レイテンシ予算ゲート：`python3 tools/perf/check_core_budget.py`；完全検証スイート：`python3 scripts/check.py --full`。</sub>

### ワークスペースの Crate 構成

| Crate | パス | 役割 |
|---|---|---|
| `oh_my_notes` | `.` | デスクトップ GPUI アプリ（`omn` シンボリックリンク／`--cli` で CLI も兼任） |
| `fdl_core` | `crates/core` | GPUI 非依存のドキュメント・Markdown/DocxXML・SQLite データベース・ボード・Mermaid・Web クリッパー・同期／バックアップコア |
| `oh_my_notes_cli` | `crates/cli` | スタンドアロン `omn` CLI、JS スクリプト実行環境、MCP サーバー |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Windows コンソール用シム（`omn.exe` として同梱） |
| `oh_my_notes_android` | `crates/android` | Android スマートフォン／タブレット版（`android/` + `android-web/`）を支える JNI ネイティブコア（`cdylib`） |

## コントリビュート

不具合報告や機能要望は [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) へお寄せください。ローカル検証は `python3 scripts/lint.py`、`bash formal/z3/verify.sh`、`python3 scripts/check.py --full` で実行できます。すべてのコントリビューター：[Contributors](https://github.com/retvyn/oh-my-notes/graphs/contributors)。

## ライセンス

ソースコードは [MIT](../../LICENSE) ライセンスで提供されます。同梱アイコンの `assets/icons/`（MIT）および `assets/editor-icons/`（MIT / Lucide ISC）は元のライセンスを保持します。**Oh-My-Notes** の名称とアプリアイコンは MIT ライセンスの対象外であり、フォーク時は差し替える必要があります。

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>
