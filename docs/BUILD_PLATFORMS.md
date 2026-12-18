# Building & Packaging Oh-My-Notes (4 Target Platforms)

Oh-My-Notes (`https://github.com/retvyn/oh-my-notes`) builds and ships simultaneously for **4 first-class desktop targets**:

| Platform | Target Triple | Shipped Artifacts |
|---|---|---|
| **macOS Apple Silicon** | `aarch64-apple-darwin` | `oh-my-notes-<version>-macos-arm64.dmg`, `oh-my-notes-<version>-macos-arm64.zip` |
| **macOS Intel** | `x86_64-apple-darwin` | `oh-my-notes-<version>-macos-x86_64.dmg`, `oh-my-notes-<version>-macos-x86_64.zip` |
| **Windows x64** | `x86_64-pc-windows-msvc` | `oh-my-notes-<version>-windows-x64-setup.exe`, `oh-my-notes-<version>-windows-x64-portable.zip` |
| **Windows ARM64** | `aarch64-pc-windows-msvc` | `oh-my-notes-<version>-windows-arm64-setup.exe`, `oh-my-notes-<version>-windows-arm64-portable.zip` |

## Workspace Binaries & Crates

| Crate | Path | Binary | Purpose |
|---|---|---|---|
| `oh_my_notes` | `.` | `oh_my_notes` (`oh_my_notes.exe`) | Desktop GPUI application (also serves CLI when invoked via `omn` symlink or `--cli`) |
| `fdl_core` | `crates/core` | *(lib)* | GPUI-free document engine, DocxXML/Markdown/SQLite/board/sync core |
| `oh_my_notes_cli` | `crates/cli` | `omn` | Standalone CLI (`omn ls`, `omn read`, `omn run`, `omn mcp`, etc.) |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | `oh_my_notes_shim` (packaged as `omn.exe`) | Windows console shim forwarding to sibling `oh_my_notes.exe --cli` |

---

## macOS (Apple Silicon `arm64` & Intel `x86_64`)

### Prerequisites
- macOS 13+ on Apple Silicon (`aarch64-apple-darwin`) or Intel (`x86_64-apple-darwin`)
- Rust stable toolchain (Edition 2024, Rust 1.88+) + `clippy`
  - For cross-compiling Intel from Apple Silicon: `rustup target add x86_64-apple-darwin` (Rosetta 2 enables running `x86_64` self-tests on Apple Silicon)
- Xcode + Apple Metal Toolchain (`xcodebuild -downloadComponent MetalToolchain` if Metal shaders fail to compile)
- Standard macOS system tools: `sips`, `iconutil`, `codesign`, `ditto`, `hdiutil`, `plutil`, `lipo`

### Local Development & Test Commands
```sh
# Fast development build & preview app bundle
cargo build --profile quick --bin oh_my_notes
PREVIEW_PROFILE=quick scripts/preview.sh

# Static hygiene & workspace checks (clippy + unit tests + guide round-trips)
python3 scripts/lint.py
scripts/check.sh --dev
scripts/check.sh

# Full release builds (app, CLI, devtools harness binary)
cargo build --workspace
cargo build --release --workspace
cargo build --release --features devtools --bin oh_my_notes

# Full workspace test suite & guide round-trips
cargo test --release --workspace --no-fail-fast
FDL_ROUNDTRIP_DIR="$PWD/shared-mock/library" cargo test --release library_round_trips -- --ignored
FDL_ROUNDTRIP_DIR="$PWD/shared-mock/library-zh" cargo test --release library_round_trips -- --ignored

# End-to-end release self-test (always uses an isolated temporary library)
tmp=$(mktemp -d)
target/release/oh_my_notes --self-test "$tmp/selftest" "$tmp/report.json"
rm -rf "$tmp"
```

### Packaging macOS `arm64` & `x86_64` (`.dmg` + `.zip`)
```sh
# Ad-hoc signed validation packages (DMG + ZIP + SHA-256 + dSYM)
SIGNING_IDENTITY='-' DMG_PLAIN=1 scripts/release.sh --target aarch64-apple-darwin
SIGNING_IDENTITY='-' DMG_PLAIN=1 scripts/release.sh --target x86_64-apple-darwin

# End-to-end verification of the packaged .app
scripts/self-test-macos.sh dist-release.*/oh-my-notes-*-macos-arm64-unsigned.zip self-test/macos-arm64
scripts/self-test-macos.sh dist-release.*/oh-my-notes-*-macos-x86_64-unsigned.zip self-test/macos-x86_64

# Signed + notarized release packages (set NOTARY_PROFILE or NOTARY_KEY_PATH + NOTARY_KEY_ID + NOTARY_ISSUER)
SIGNING_IDENTITY="Developer ID Application: <Your Team>" \
NOTARY_PROFILE="<keychain-profile>" \
scripts/release.sh --target aarch64-apple-darwin
```
Artifacts produced under `dist-release.<id>/`:
- `oh-my-notes-<version>-macos-<arch>[-unsigned].dmg` (+ `.sha256`) — Finder drag-to-Applications disk image containing `Oh My Notes.app` (`com.ohmynotes.app`, `ohmynotes://` + legacy `ohmynote://`, embedded `Contents/MacOS/omn -> oh_my_notes` symlink).
- `oh-my-notes-<version>-macos-<arch>[-unsigned].zip` (+ `.sha256`) — zip archive of `Oh My Notes.app`.
- `dSYM-oh-my-notes-<version>-macos-<arch>.zip` — debug line tables (keep privately for symbolication; never published).

---

## Windows (`x64` & `ARM64`)

### Prerequisites
- Windows 10 (1809 / 10.0.17763+) or Windows 11 (`x64` or `ARM64`)
- Visual Studio 2022/2026 Build Tools with **Desktop development with C++**:
  - Windows x64: `Microsoft.VisualStudio.Component.VC.Tools.x86.x64`
  - Windows ARM64: `Microsoft.VisualStudio.Component.VC.Tools.ARM64` **plus LLVM `clang.exe` on `PATH`** (required by `ring` to assemble ARM64 `.S` files; leave default `cl.exe` as `CC` so `rquickjs-sys` compiles with MSVC flags)
  - Windows 10/11 SDK (`rc.exe`, `fxc.exe`, and arch-matched `vcruntime140.dll` redistributable)
- Rust stable toolchain (`x86_64-pc-windows-msvc` and/or `aarch64-pc-windows-msvc`) + `clippy`
- Python 3 (for `scripts/lint.py` and `scripts/check.py`)
- [Inno Setup 6.3+](https://jrsoftware.org/isinfo.php) (`ISCC.exe`, required for `x64compatible` and `arm64` architecture directives)

### Native Build, Test & Packaging (PowerShell)

**Windows x64 (`x86_64-pc-windows-msvc`):**
```powershell
$vswhere = "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe"
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
Import-Module "$vs/Common7/Tools/Microsoft.VisualStudio.DevShell.dll"
Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64'

cargo build --release --locked
python scripts/check.py --full
scripts/package-windows.ps1 -Target x86_64-pc-windows-msvc -Iscc "${env:ProgramFiles(x86)}/Inno Setup 6/ISCC.exe"

$setup = Get-ChildItem dist/windows/unsigned/oh-my-notes-*-windows-x64-setup.exe | Select-Object -First 1
scripts/self-test-windows.ps1 -Installer $setup.FullName -Output self-test/windows-x64
```

**Windows ARM64 (`aarch64-pc-windows-msvc`):**
```powershell
$vswhere = "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe"
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.ARM64 -property installationPath
Import-Module "$vs/Common7/Tools/Microsoft.VisualStudio.DevShell.dll"
Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=arm64 -host_arch=arm64'
# Ensure LLVM clang.exe is on PATH for ring's ARM64 assembly (without overriding CC=clang)
$env:PATH = "$vs/VC/Tools/Llvm/ARM64/bin;$env:PATH"

cargo build --release --locked --target aarch64-pc-windows-msvc
cargo test --release --locked --workspace --target aarch64-pc-windows-msvc --no-fail-fast
scripts/package-windows.ps1 -Target aarch64-pc-windows-msvc -Iscc "${env:ProgramFiles(x86)}/Inno Setup 6/ISCC.exe"

$setup = Get-ChildItem dist/windows/unsigned/oh-my-notes-*-windows-arm64-setup.exe | Select-Object -First 1
scripts/self-test-windows.ps1 -Installer $setup.FullName -Output self-test/windows-arm64
```

Artifacts produced under `dist/windows/{unsigned,signed}/`:
- `oh-my-notes-<version>-windows-<x64|arm64>-setup.exe` (+ `.sha256`) — per-user Inno Setup installer (`packaging/windows/oh-my-notes.iss`) registering `OhMyNotes.Markdown`, optional Explorer folder menu (`Directory\shell\OhMyNotes`), `ohmynotes://` (plus legacy `ohmynote://`) URL protocol, `oh_my_notes.exe`, and `omn.exe` on PATH.
- `oh-my-notes-<version>-windows-<x64|arm64>-portable.zip` (+ `.sha256`) — self-contained portable archive with `portable.txt`.
- `oh-my-notes-<version>-windows-<x64|arm64>.pdb` — MSVC debug symbols (keep privately; never published).

### Cross-Checking `cfg(windows)` Code from macOS / Linux
```sh
rustup target add x86_64-pc-windows-gnu
CFLAGS_x86_64_pc_windows_gnu=-D_WIN32_WINNT=0x0A00 \
  cargo clippy --workspace --locked --all-targets --target x86_64-pc-windows-gnu -- -D warnings
```

### Installer Contract Test
`tests/windows_installer.rs` validates `packaging/windows/oh-my-notes.iss` (`x64` & `arm64`) and `src/update.rs` on every platform as part of `cargo test`:
```sh
cargo test --profile quick --test windows_installer
```

---

## GitHub Actions CI & Releases

### Continuous Integration (`.github/workflows/ci.yml`)
- **`quick`** (pushes to `main`): `macos-arm64` lint + vendor-sync + clippy, `macos-x86_64` cross-cfg clippy, and `x86_64-pc-windows-gnu` cfg clippy (default + `devtools`, `-D warnings`).
- **`macos-arm64`** (`macos-15`): full release build, `scripts/check.py --full`, multi-device sync fuzzing, `scripts/release.sh --target aarch64-apple-darwin`, `scripts/self-test-macos.sh`.
- **`macos-x86_64`** (`macos-15` cross-compile + Rosetta 2): workspace clippy, `scripts/release.sh --target x86_64-apple-darwin`, `scripts/self-test-macos.sh`.
- **`windows-x64`** (`windows-latest`): full MSVC release build, `scripts/check.py --full`, `scripts/package-windows.ps1 -Target x86_64-pc-windows-msvc`, installer + portable ZIP self-tests.
- **`windows-arm64`** (`windows-11-arm`): native ARM64 MSVC + Clang (`ring`) build, clippy, workspace tests, `scripts/package-windows.ps1 -Target aarch64-pc-windows-msvc`, native installer + portable ZIP self-tests.

### Automated 4-Platform Releases (`.github/workflows/release.yml`)
- Triggers on version tags (`v*`) or manual `workflow_dispatch` (with `draft`, `prerelease`, optional `tag`, and `publish_release` inputs).
- **`preflight`**: runs `python3 scripts/lint.py` and enforces exact version lockstep between the release tag and `Cargo.toml` / workspace manifests.
- **`build-macos`** (`arm64` & `x86_64` on `macos-15`) and **`build-windows`** (`x64` on `windows-latest` & `arm64` on `windows-11-arm`): build, verify binary architectures (`lipo` / PE COFF machine header), run `--self-test`, optionally sign & notarize when repository secrets are configured (with clean unsigned fallback), and archive debug symbols privately (`dSYM-*.zip`, `*.pdb.zip`).
- **`publish`**: verifies all 8 platform assets exist, generates `SHA256SUMS.txt`, and publishes the GitHub Release via `softprops/action-gh-release`.
