#!/usr/bin/env bash
# Runs the desktop preview off screen and saves a picture of it.
#   scripts/preview.sh out.png [seconds] [WIDTHxHEIGHT] [-- xdotool arguments]
# Clicks and keys after `--` are sent before the picture, e.g. `-- mousemove 200 300 click 1`.
set -euo pipefail
out=${1:?output file}; wait=${2:-3}; size=${3:-412x915}
shift $(( $# < 3 ? $# : 3 )); [[ "${1:-}" == -- ]] && shift
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
bin=${HOMELAB_BIN:-${CARGO_TARGET_DIR:-$root/target}/debug/homelab}
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json HOMELAB_PREVIEW_SIZE=$size OUT=$out WAIT=$wait BIN=$bin
unset WAYLAND_DISPLAY
# `xvfb-run -a` can give one display to two pictures drawn at once, so the number comes from here.
exec timeout 60 xvfb-run -n $(( 1000 + $$ % 30000 )) -s "-screen 0 ${size}x24" bash -c '
  "$BIN" > "${OUT%.png}.log" 2>&1 & app=$!
  trap "kill $app 2>/dev/null || true" EXIT
  sleep "$WAIT"
  if (( $# )); then xdotool "$@"; sleep 1; fi
  kill -0 $app || { cat "${OUT%.png}.log"; exit 1; }
  import -window root "$OUT"' _ "$@"
