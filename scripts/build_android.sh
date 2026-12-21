#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export ANDROID_HOME="${ANDROID_HOME:-/opt/android-sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-${ANDROID_HOME}/ndk/28.2.13676358}"

echo "==> Building librf3d.so (arm64-v8a, release, 16KB ELF aligned)..."
cd "${ROOT_DIR}"
cargo ndk -t arm64-v8a --platform 29 -o android/app/src/main/jniLibs build --release -p rf3d-app

echo "==> Building signed Android APK..."
cd "${ROOT_DIR}/android"
gradle :app:assembleRelease --no-daemon

mkdir -p "${ROOT_DIR}/dist"
APK_SRC="${ROOT_DIR}/android/app/build/outputs/apk/release/app-release.apk"
APK_DST="${ROOT_DIR}/dist/Rf3D-v0.1.1-arm64-v8a.apk"
cp "${APK_SRC}" "${APK_DST}"

echo "==> APK ready: ${APK_DST}"
ls -lh "${APK_DST}"
