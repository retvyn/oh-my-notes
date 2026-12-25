#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

mode="dev"
rust_profile="release"
gradle_offline="auto"

while [ $# -gt 0 ]; do
  case "$1" in
    --debug)
      mode="dev"
      rust_profile="debug"
      shift
      ;;
    --release)
      mode="dev"
      rust_profile="release"
      shift
      ;;
    --release-apks)
      mode="release-apks"
      rust_profile="android-dist"
      shift
      ;;
    --online)
      gradle_offline="false"
      shift
      ;;
    --offline)
      gradle_offline="true"
      shift
      ;;
    -h|--help)
      cat <<'EOF'
Usage: scripts/build-android.sh [--debug|--release|--release-apks] [--offline|--online]
  Default / --release : Build arm64-v8a Rust core (release) + app-debug.apk for fast local dev.
  --debug             : Build arm64-v8a Rust core (debug) + app-debug.apk.
  --release-apks      : Build size-optimized slimmed release APKs (arm64-v8a + universal)
                        into dist/android/ with SHA256SUMS.txt.
  --online / --offline: Override Gradle offline mode (defaults to offline locally, online in CI).
EOF
      exit 0
      ;;
    *)
      echo "build-android.sh: unknown option: $1" >&2
      exit 2
      ;;
  esac
done

if [ "$gradle_offline" = "auto" ]; then
  if [ "${CI:-false}" = "true" ]; then
    gradle_offline="false"
  else
    gradle_offline="true"
  fi
fi

export ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-$ANDROID_HOME}"

if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
  if [ -d "$ANDROID_HOME/ndk/27.3.13750724" ]; then
    ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.3.13750724"
  elif [ -d "$ANDROID_HOME/ndk" ]; then
    newest_ndk="$(ls -1 "$ANDROID_HOME/ndk" 2>/dev/null | sort -V | tail -n 1 || true)"
    if [ -n "$newest_ndk" ] && [ -d "$ANDROID_HOME/ndk/$newest_ndk" ]; then
      ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$newest_ndk"
    fi
  fi
fi

if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo "build-android.sh: Android NDK not found under $ANDROID_HOME/ndk" >&2
  exit 1
fi
export ANDROID_NDK_HOME

if [ -z "${JAVA_HOME:-}" ] || [ ! -x "${JAVA_HOME}/bin/java" ]; then
  if [ -n "${JAVA_HOME_21_X64:-}" ] && [ -x "$JAVA_HOME_21_X64/bin/java" ]; then
    JAVA_HOME="$JAVA_HOME_21_X64"
  elif [ -d "$HOME/.jenv/versions/21" ]; then
    JAVA_HOME="$HOME/.jenv/versions/21"
  elif [ -x /usr/libexec/java_home ]; then
    JAVA_HOME="$(/usr/libexec/java_home -v 21 2>/dev/null || true)"
  fi
fi

if [ -z "${JAVA_HOME:-}" ] || [ ! -x "$JAVA_HOME/bin/java" ]; then
  echo "build-android.sh: Java 21 not found (checked JAVA_HOME, JAVA_HOME_21_X64, ~/.jenv/versions/21, java_home -v 21)" >&2
  exit 1
fi
export JAVA_HOME

for bin_dir in "$JAVA_HOME/bin" "/opt/homebrew/opt/rustup/bin" "/usr/local/opt/rustup/bin" "$HOME/.cargo/bin"; do
  if [ -d "$bin_dir" ]; then
    PATH="$bin_dir:$PATH"
  fi
done
export PATH

if ! command -v cargo >/dev/null 2>&1; then
  echo "build-android.sh: cargo not found in PATH" >&2
  exit 1
fi

if ! command -v npm >/dev/null 2>&1; then
  echo "build-android.sh: npm not found in PATH" >&2
  exit 1
fi

prebuilt_root="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt"
ndk_host_dir=""
for candidate in darwin-arm64 darwin-x86_64 linux-x86_64; do
  if [ -d "$prebuilt_root/$candidate/bin" ]; then
    ndk_host_dir="$prebuilt_root/$candidate/bin"
    break
  fi
done
if [ -z "$ndk_host_dir" ]; then
  echo "build-android.sh: NDK LLVM toolchain not found under $prebuilt_root" >&2
  exit 1
fi

resolve_version() {
  if [ -n "${RELEASE_VERSION:-}" ]; then
    printf '%s' "$RELEASE_VERSION"
    return
  fi
  sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1
}

VERSION="$(resolve_version)"
if [ -z "$VERSION" ]; then
  echo "build-android.sh: failed to determine version from Cargo.toml" >&2
  exit 1
fi

run_gradle() {
  local gradle_cmd=()
  if [ -x "android/gradlew" ]; then
    gradle_cmd=(./android/gradlew)
  else
    local cached_gradle=""
    for candidate in "$HOME/.gradle/wrapper/dists/gradle-8.11.1-bin"/*/gradle-8.11.1/bin/gradle; do
      if [ -x "$candidate" ]; then
        cached_gradle="$candidate"
        break
      fi
    done
    if [ -z "$cached_gradle" ]; then
      echo "build-android.sh: neither executable ./android/gradlew nor cached gradle-8.11.1 found" >&2
      exit 1
    fi
    gradle_cmd=("$cached_gradle")
  fi

  if [ "$gradle_offline" = "true" ]; then
    "${gradle_cmd[@]}" -p android --offline "$@"
  else
    "${gradle_cmd[@]}" -p android "$@"
  fi
}

format_mb() {
  awk -v b="$1" 'BEGIN { printf "%.2f", b / 1048576 }'
}

build_rust_abi() {
  local abi="$1"
  local rust_target="$2"
  local clang_prefix="$3"
  local page_size_flag="$4"

  if command -v rustup >/dev/null 2>&1; then
    if ! rustup target list --installed | grep -qx "$rust_target"; then
      echo "build-android.sh: rustup target '$rust_target' is not installed (run: rustup target add $rust_target)" >&2
      exit 1
    fi
  fi

  local cc="$ndk_host_dir/${clang_prefix}26-clang"
  local cxx="$ndk_host_dir/${clang_prefix}26-clang++"
  local ar="$ndk_host_dir/llvm-ar"
  local ranlib="$ndk_host_dir/llvm-ranlib"
  local strip_bin="$ndk_host_dir/llvm-strip"

  if [ ! -x "$cc" ]; then
    echo "build-android.sh: missing NDK compiler: $cc" >&2
    exit 1
  fi

  local target_under="${rust_target//-/_}"
  local target_upper
  target_upper="$(printf '%s' "$target_under" | tr '[:lower:]' '[:upper:]')"

  local rustflags="-C link-arg=-Wl,--gc-sections -C link-arg=-Wl,--exclude-libs,ALL"
  if [ -n "$page_size_flag" ]; then
    rustflags="$rustflags -C link-arg=-Wl,-z,max-page-size=$page_size_flag"
  fi

  local cflags="-Os -ffunction-sections -fdata-sections"

  echo "==> Building liboh_my_notes_android.so (profile=$rust_profile, abi=$abi, target=$rust_target)..."
  env \
    "CARGO_TARGET_${target_upper}_LINKER=$cc" \
    "CARGO_TARGET_${target_upper}_RUSTFLAGS=$rustflags" \
    "CC_${target_under}=$cc" \
    "CXX_${target_under}=$cxx" \
    "AR_${target_under}=$ar" \
    "RANLIB_${target_under}=$ranlib" \
    "CFLAGS_${target_under}=$cflags" \
    "CXXFLAGS_${target_under}=$cflags" \
    cargo build --locked --target "$rust_target" ${cargo_profile_args[@]+"${cargo_profile_args[@]}"} -p oh_my_notes_android

  local built_so="${CARGO_TARGET_DIR:-target}/$rust_target/$rust_out_dir/liboh_my_notes_android.so"
  if [ ! -f "$built_so" ]; then
    echo "build-android.sh: expected Rust output not found: $built_so" >&2
    exit 1
  fi

  local out_dir="$jni_dir/$abi"
  local out_so="$out_dir/liboh_my_notes_android.so"
  mkdir -p "$out_dir"
  cp "$built_so" "$out_so"

  if [ "$rust_profile" != "debug" ] && [ -x "$strip_bin" ]; then
    "$strip_bin" --strip-unneeded "$out_so"
  fi

  local so_bytes
  so_bytes="$(wc -c < "$out_so" | tr -d ' ')"
  printf '    -> %s (%s bytes / %s MB)\n' "$out_so" "$so_bytes" "$(format_mb "$so_bytes")"
}

find_apksigner() {
  local candidate=""
  if [ -d "$ANDROID_HOME/build-tools" ]; then
    for tool in $(ls -1 "$ANDROID_HOME/build-tools" 2>/dev/null | sort -Vr); do
      if [ -x "$ANDROID_HOME/build-tools/$tool/apksigner" ]; then
        candidate="$ANDROID_HOME/build-tools/$tool/apksigner"
        break
      fi
    done
  fi
  printf '%s' "$candidate"
}

echo "==> Building android-web Studio bundle..."
if [ ! -d "android-web/node_modules" ]; then
  if [ "${CI:-false}" = "true" ] && [ -f "android-web/package-lock.json" ]; then
    (cd android-web && npm ci --no-audit --no-fund)
  else
    (cd android-web && npm install --no-audit --no-fund)
  fi
fi
(cd android-web && npm run build)

jni_dir="android/app/src/main/jniLibs"
cargo_profile_args=()
rust_out_dir="debug"
if [ "$rust_profile" = "release" ]; then
  cargo_profile_args=(--release)
  rust_out_dir="release"
elif [ "$rust_profile" = "android-dist" ]; then
  cargo_profile_args=(--profile android-dist)
  rust_out_dir="android-dist"
fi

if [ "$mode" = "dev" ]; then
  rm -rf "$jni_dir/armeabi-v7a" "$jni_dir/x86_64"
  build_rust_abi "arm64-v8a" "aarch64-linux-android" "aarch64-linux-android" "16384"

  echo "==> Building Android Debug APK (offline=$gradle_offline)..."
  run_gradle assembleDebug "-PreleaseVersion=$VERSION"

  apk_path="android/app/build/outputs/apk/debug/app-debug.apk"
  if [ ! -f "$apk_path" ]; then
    echo "build-android.sh: missing APK output: $apk_path" >&2
    exit 1
  fi

  apk_bytes="$(wc -c < "$apk_path" | tr -d ' ')"
  echo "==> Build succeeded:"
  printf '  - %s (%s bytes / %s MB)\n' "$apk_path" "$apk_bytes" "$(format_mb "$apk_bytes")"
  exit 0
fi

echo "==> Preparing multi-ABI slimmed Android release build (version=$VERSION)..."
rm -rf "$jni_dir"
build_rust_abi "arm64-v8a" "aarch64-linux-android" "aarch64-linux-android" "16384"
build_rust_abi "armeabi-v7a" "armv7-linux-androideabi" "armv7a-linux-androideabi" ""
build_rust_abi "x86_64" "x86_64-linux-android" "x86_64-linux-android" "16384"

echo "==> Building slimmed Release APKs (arm64-v8a + universal, offline=$gradle_offline)..."
run_gradle assembleRelease -PenableAbiSplits=true "-PreleaseVersion=$VERSION"

release_dir="android/app/build/outputs/apk/release"
src_arm64="$release_dir/app-arm64-v8a-release.apk"
src_universal="$release_dir/app-universal-release.apk"

for f in "$src_arm64" "$src_universal"; do
  if [ ! -f "$f" ]; then
    echo "build-android.sh: expected release APK not found: $f" >&2
    ls -la "$release_dir" >&2 || true
    exit 1
  fi
done

dist_dir="dist/android"
mkdir -p "$dist_dir"
out_arm64="$dist_dir/oh-my-notes-${VERSION}-android-arm64-v8a.apk"
out_universal="$dist_dir/oh-my-notes-${VERSION}-android-universal.apk"
cp "$src_arm64" "$out_arm64"
cp "$src_universal" "$out_universal"

echo "==> Verifying APK ABI layout & signatures..."
arm64_abis="$(unzip -Z1 "$out_arm64" | grep '^lib/.*\.so$' | sort)"
if [ "$arm64_abis" != "lib/arm64-v8a/liboh_my_notes_android.so" ]; then
  echo "build-android.sh: unexpected native libs in $out_arm64:" >&2
  echo "$arm64_abis" >&2
  exit 1
fi

univ_abis="$(unzip -Z1 "$out_universal" | grep '^lib/.*\.so$' | sort)"
for expected_so in \
  "lib/arm64-v8a/liboh_my_notes_android.so" \
  "lib/armeabi-v7a/liboh_my_notes_android.so" \
  "lib/x86_64/liboh_my_notes_android.so"; do
  if ! printf '%s\n' "$univ_abis" | grep -qx "$expected_so"; then
    echo "build-android.sh: missing $expected_so in $out_universal" >&2
    echo "$univ_abis" >&2
    exit 1
  fi
done

apksigner_bin="$(find_apksigner)"
if [ -n "$apksigner_bin" ]; then
  "$apksigner_bin" verify --print-certs "$out_arm64" >/dev/null
  "$apksigner_bin" verify --print-certs "$out_universal" >/dev/null
  echo "    apksigner verify: OK"
fi

(
  cd "$dist_dir"
  if command -v sha256sum >/dev/null 2>&1; then
    LC_ALL=C sha256sum \
      "oh-my-notes-${VERSION}-android-arm64-v8a.apk" \
      "oh-my-notes-${VERSION}-android-universal.apk" > SHA256SUMS.txt
  else
    LC_ALL=C shasum -a 256 \
      "oh-my-notes-${VERSION}-android-arm64-v8a.apk" \
      "oh-my-notes-${VERSION}-android-universal.apk" > SHA256SUMS.txt
  fi
)

arm64_bytes="$(wc -c < "$out_arm64" | tr -d ' ')"
univ_bytes="$(wc -c < "$out_universal" | tr -d ' ')"
echo "==> Android Release APKs ready:"
printf '  - %s (%s bytes / %s MB)\n' "$out_arm64" "$arm64_bytes" "$(format_mb "$arm64_bytes")"
printf '  - %s (%s bytes / %s MB)\n' "$out_universal" "$univ_bytes" "$(format_mb "$univ_bytes")"
echo "  - $dist_dir/SHA256SUMS.txt"
