#!/usr/bin/env bash
# Every Rust check. Desktop and Android run side by side with half the cores each, under the
# build lock that all projects on this machine share.
set -uo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd); cd "$root"
if [[ -z "${HOMELAB_LOCKED:-}" ]] && command -v flock > /dev/null; then
    mkdir -p "$HOME/.cache/sonora-perf"
    HOMELAB_LOCKED=1 exec flock "$HOME/.cache/sonora-perf/build.lock" nice -n 10 "$0" "$@"
fi
export PATH=$HOME/.cargo/bin:$PATH RUSTC_WRAPPER=
sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
ndk=${ANDROID_NDK_HOME:-$sdk/ndk/28.2.13676358}
llvm=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
jobs=$(( ($(nproc) + 1) / 2 )); logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
cargo fmt --all --check > "$logs/fmt" 2>&1 & fmt=$!
{ cargo clippy --locked -j"$jobs" --workspace --all-targets -- -D warnings \
    && cargo test --locked -j"$jobs" --workspace --no-fail-fast; } > "$logs/desktop" 2>&1 & desktop=$!
CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$root/target}/android-check ANDROID_NDK_HOME=$ndk \
    CC_aarch64_linux_android=$llvm/aarch64-linux-android29-clang \
    CXX_aarch64_linux_android=$llvm/aarch64-linux-android29-clang++ \
    AR_aarch64_linux_android=$llvm/llvm-ar \
    CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$llvm/aarch64-linux-android29-clang \
    cargo clippy --locked -j"$jobs" -p homelab -p android_host --lib --target aarch64-linux-android \
    -- -D warnings > "$logs/android" 2>&1 & android=$!
failed=0
for part in fmt desktop android; do
    if wait "${!part}"; then echo "$part: ok"; else echo "$part: FAILED"; tail -60 "$logs/$part"; failed=1; fi
done
grep -hE '^test result|panicked' "$logs/desktop" | sort | uniq -c
exit $failed
