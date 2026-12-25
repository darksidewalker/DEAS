#!/usr/bin/env bash
# Linux build: frontend + binary (+ optional bundles). Output: artifacts/deas-linux-amd64
# A plain run uses the fast `local` Cargo profile (thin LTO, parallel codegen; ~4x faster rebuilds, slightly larger binary);
# --bundle/--release (or DEAS_CARGO_PROFILE=release) use the fully optimised `release` profile that published assets ship with.
# --release additionally stages a versioned release folder, cross-building Windows with cargo xwin when installed: artifacts/releases/v<version>/
# It holds the raw executables plus packed copies (.tar.gz for Linux, .7z for Windows when 7z is installed).
set -euo pipefail
cd "$(dirname "$0")"
if [ "${1:-}" = "--release" ]; then
  STATUS=$(git status --porcelain --untracked-files=all)
  [ -z "$STATUS" ] || { echo "release requires a clean tracked and untracked source tree" >&2; exit 1; }
  V=$(node -p "require('./package.json').version")
  D="artifacts/releases/v$V"
  [ ! -e "$D" ] || { echo "release destination already exists: $D" >&2; exit 1; }
  mkdir -p artifacts/releases
  S=$(mktemp -d artifacts/releases/.staging-XXXXXX)
  trap 'rm -rf -- "$S"' EXIT
  TARGETS='x86_64-unknown-linux-gnu'
fi
# Keep Cargo and Tauri outputs aligned, including a caller-selected target directory.
CARGO_TARGET_DIR="$(node -e 'console.log(require("path").resolve(process.env.CARGO_TARGET_DIR || "src-tauri/target"))')"
export CARGO_TARGET_DIR
[ -d node_modules ] || npm ci
npm run build
PROFILE="${DEAS_CARGO_PROFILE:-local}"
case "${1:-}" in --bundle|--release) PROFILE=release ;; esac
case "$PROFILE" in local|release) ;; *) echo "DEAS_CARGO_PROFILE must be local or release" >&2; exit 1 ;; esac
cargo build --manifest-path src-tauri/Cargo.toml --locked --profile "$PROFILE"
mkdir -p artifacts
cp "$CARGO_TARGET_DIR/$PROFILE/deas" artifacts/.deas-linux-amd64.new
mv -f artifacts/.deas-linux-amd64.new artifacts/deas-linux-amd64   # atomic swap; a running app keeps its old inode
if { [ "${1:-}" = "--bundle" ] || [ "${1:-}" = "--release" ]; } && command -v patchelf >/dev/null 2>&1; then
  # shortcut: bundles need patchelf (deb/AppImage); skipped when absent.
  if [ "${1:-}" = "--release" ]; then DEST_COPY="$S"; else DEST_COPY="artifacts/releases"; mkdir -p "$DEST_COPY"; fi
  touch "$CARGO_TARGET_DIR/.bundle-start"
  npx tauri build --bundles deb,appimage
  # Only files written by this invocation are staged; stale bundles are excluded.
  while IFS= read -r -d '' file; do cp "$file" "$DEST_COPY/"; done < <(find "$CARGO_TARGET_DIR/release/bundle" \( -path '*/deb/*.deb' -o -path '*/appimage/*.AppImage' \) -type f -newer "$CARGO_TARGET_DIR/.bundle-start" -print0)
fi
if [ "${1:-}" = "--release" ]; then
  cp artifacts/deas-linux-amd64 "$S/deas-linux-amd64"
  # Packed copy for updaters that unpack; the raw file stays for older ones. The archive holds only
  # the executable and no local user or group names.
  tar -C "$S" --format=gnu --owner=0 --group=0 --numeric-owner --mode=755 -cf - deas-linux-amd64 | gzip -9n > "$S/deas-linux-amd64.tar.gz"
  # shortcut: deb/AppImage/NSIS/portable-zip bundles need Windows-only tools
  # (makensis) or patchelf; skipped here, upgrade on a native Windows runner.
  if cargo xwin --version >/dev/null 2>&1; then
    cargo xwin build --manifest-path src-tauri/Cargo.toml --locked --release --target x86_64-pc-windows-msvc
    cp "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/deas.exe" "$S/deas.exe"
    TARGETS+=',x86_64-pc-windows-msvc'
    # Packed copy of the Windows executable for updaters that unpack; the raw file stays.
    SEVENZ=$(command -v 7z || command -v 7zz || command -v 7za || true)
    if [ -n "$SEVENZ" ]; then
      (cd "$S" && "$SEVENZ" a -t7z -mx=9 -m0=BCJ -m1=LZMA2 -bso0 -bsp0 -- deas-windows-amd64.7z deas.exe)
    else
      echo "7z not installed: deas-windows-amd64.7z skipped" >&2
    fi
  else
    echo "cargo xwin not installed: Windows artifacts skipped" >&2
  fi
  # glibc floor straight from the binary (no nested quotes in the node line).
  GLIBC_FLOOR=$(objdump -T artifacts/deas-linux-amd64 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1 | sed 's/GLIBC_//' || true)
  [ -n "$GLIBC_FLOOR" ] || GLIBC_FLOOR='2.39'
  node -e "
    const p=require('./package.json'),fs=require('fs'),cp=require('child_process'),s=c=>cp.execSync(c,{encoding:'utf8'}).trim();
    fs.writeFileSync(process.argv[1]+'/BUILD-MANIFEST.json',JSON.stringify({
      version:p.version,sourceCommit:s('git rev-parse HEAD'),sourceTree:s('git rev-parse HEAD^{tree}'),
      builtLocally:true,signed:false,
      toolchain:{rust:s('rustc --version'),node:process.version},
      targets:process.argv[2].split(','),
      linuxDirectGlibcMinimum:process.argv[3]},null,2)+'\n')" "$S" "$TARGETS" "$GLIBC_FLOOR"
  (cd "$S" && find . -maxdepth 1 -type f ! -name SHA256SUMS -printf '%f\0' | sort -z | xargs -0 sha256sum -- > SHA256SUMS)
  # Never merge a release into another invocation's destination.
  mv -T -n -- "$S" "$D"
  [ ! -e "$S" ] || { echo "release destination already exists: $D" >&2; exit 1; }
  echo "release staged: $D"
fi
echo "built: artifacts/deas-linux-amd64 ($(sha256sum artifacts/deas-linux-amd64 | cut -c1-16))"
