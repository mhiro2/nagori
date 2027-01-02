#!/usr/bin/env bash
# Smoke-test the Linux (Wayland) clipboard pipeline end-to-end against a
# freshly built `nagori` daemon. Drives a real wl_data_control selection via
# `wl-copy` / `wl-paste` so the `LinuxClipboard` capture path, IPC, storage,
# search, and copy-back all run the same code the desktop app uses.
#
# The script assumes a Wayland compositor that exposes
# `wlr_data_control_manager_v1` (e.g. `sway --headless`) is already running
# and `$WAYLAND_DISPLAY` / `$XDG_RUNTIME_DIR` are set. It does not start the
# compositor itself; the CI workflow does that.
#
# Usage:
#   scripts/e2e-linux.sh
#   NAGORI_E2E_BIN=/path/to/nagori scripts/e2e-linux.sh
set -euo pipefail

if [[ "$(uname)" != "Linux" ]]; then
  echo "e2e-linux.sh: this script is Linux-only" >&2
  exit 2
fi

if [[ -z "${WAYLAND_DISPLAY:-}" ]]; then
  echo "e2e-linux.sh: WAYLAND_DISPLAY is not set; start a Wayland compositor first" >&2
  exit 2
fi

for tool in wl-copy wl-paste jq; do
  if ! command -v "${tool}" >/dev/null 2>&1; then
    echo "e2e-linux.sh: required tool not found on PATH: ${tool}" >&2
    exit 2
  fi
done

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${NAGORI_E2E_BIN:-${REPO_ROOT}/target/release/nagori}"
if [[ ! -x "${BIN}" ]]; then
  echo "e2e-linux.sh: nagori binary not found at ${BIN}" >&2
  echo "  hint: cargo build --release -p nagori-cli" >&2
  exit 2
fi

WORK_DIR="$(mktemp -d -t nagori-e2e.XXXXXX)"
SOCKET="${WORK_DIR}/nagori.sock"
DB="${WORK_DIR}/nagori.sqlite"
DAEMON_LOG="${WORK_DIR}/daemon.log"
CLI_ERR="${WORK_DIR}/cli.err"
RESTORE_CLIPBOARD="${WORK_DIR}/clipboard.bak"
DAEMON_PID=""
CLIPBOARD_SAVED=0

# Re-root HOME so `dirs::data_local_dir()` (used by both daemon and CLI for
# the IPC auth-token file) resolves into the temp work dir. Without this, a
# local run would clobber `~/.local/share/nagori/nagori.token` and break any
# nagori daemon/CLI session the developer already has open. XDG_DATA_HOME
# is also pinned so the redirect survives even if the environment already
# defines it.
export HOME="${WORK_DIR}/home"
export XDG_DATA_HOME="${HOME}/.local/share"
mkdir -p "${XDG_DATA_HOME}/nagori"

# Save the user's current clipboard so a local run does not nuke it. The
# capture is best-effort — `wl-paste` returns non-zero when the selection
# is empty, which is fine. Use raw bytes (no `--no-newline`) so the
# restore round-trip preserves a trailing newline if the user had one.
if wl-paste > "${RESTORE_CLIPBOARD}" 2>/dev/null; then
  CLIPBOARD_SAVED=1
fi

cleanup() {
  local rc=$?
  if [[ -n "${DAEMON_PID}" ]] && kill -0 "${DAEMON_PID}" 2>/dev/null; then
    kill "${DAEMON_PID}" 2>/dev/null || true
    wait "${DAEMON_PID}" 2>/dev/null || true
  fi
  if [[ "${CI:-}" != "true" ]] && (( CLIPBOARD_SAVED == 1 )); then
    wl-copy < "${RESTORE_CLIPBOARD}" 2>/dev/null || true
  fi
  if [[ ${rc} -ne 0 ]]; then
    echo "::group::daemon log (${DAEMON_LOG})"
    cat "${DAEMON_LOG}" 2>/dev/null || true
    echo "::endgroup::"
    if [[ -s "${CLI_ERR}" ]]; then
      echo "::group::last cli stderr (${CLI_ERR})"
      cat "${CLI_ERR}"
      echo "::endgroup::"
    fi
  fi
  rm -rf "${WORK_DIR}"
  exit ${rc}
}
trap cleanup EXIT

step() { printf "\n--- %s ---\n" "$*"; }

run_cli() { "${BIN}" --ipc "${SOCKET}" "$@"; }

wait_for() {
  local desc="$1"; shift
  local deadline=$(( $(date +%s) + 30 ))
  while (( $(date +%s) < deadline )); do
    if "$@"; then return 0; fi
    sleep 0.2
  done
  echo "timeout waiting for ${desc}" >&2
  return 1
}

# Start the daemon in the background. Extra arguments are passed to `env`
# (`KEY=VALUE` assignments or `-u KEY`) and apply to the daemon process
# only, so a later restart can flip an opt-in (e.g. Linux auto-paste)
# without leaking the variable into the CLI invocations or the developer's
# shell.
start_daemon() {
  env "$@" "${BIN}" \
    --ipc "${SOCKET}" \
    --db "${DB}" \
    daemon run \
    --capture-interval-ms 200 \
    --maintenance-interval-min 60 \
    >> "${DAEMON_LOG}" 2>&1 &
  DAEMON_PID=$!

  wait_for "ipc socket" test -S "${SOCKET}"
  wait_for "daemon health" run_cli daemon status >/dev/null
}

# Ask the daemon to exit via IPC and wait for the process to go away on its
# own; never force-kill, so a hang in the shutdown path fails the test. The
# deadline has to cover the daemon's full drain budget (IPC shutdown grace
# of 5s plus supervisor / worker join slack of a few seconds), otherwise a
# slow-but-legitimate shutdown would be reported as a hang.
stop_daemon() {
  run_cli daemon stop >/dev/null
  for _ in $(seq 1 200); do
    kill -0 "${DAEMON_PID}" 2>/dev/null || break
    sleep 0.1
  done
  if kill -0 "${DAEMON_PID}" 2>/dev/null; then
    echo "daemon did not exit after 'nagori daemon stop'" >&2
    return 1
  fi
  # Reap the process and surface a non-zero exit from the shutdown path,
  # which `kill -0` alone would hide.
  local status=0
  wait "${DAEMON_PID}" || status=$?
  DAEMON_PID=""
  if (( status != 0 )); then
    echo "daemon exited with status ${status} after 'nagori daemon stop'" >&2
    return 1
  fi
}

step "start daemon"
# Explicitly drop any auto-paste opt-in inherited from the developer's shell
# so the "refused by default" step below really exercises the default.
start_daemon -u NAGORI_LINUX_AUTO_PASTE

# The first clipboard the capture loop sees only seeds its baseline (a copy
# made before the daemon started is never recorded), so a marker copied
# before that first tick would never be captured. Copy throwaway values until
# one is recorded; from then on every copy is new to the loop.
prime_capture() {
  local copy_cmd="$1" attempt probe deadline
  for attempt in 1 2 3 4 5 6 7 8 9 10; do
    probe="nagori e2e warm-up ${attempt} ${RANDOM}"
    printf %s "${probe}" | ${copy_cmd}
    deadline=$(( $(date +%s) + 2 ))
    while (( $(date +%s) < deadline )); do
      if [[ "$(run_cli list --limit 1 --json 2> "${CLI_ERR}" \
        | jq -r '.[0].text // .[0].preview // ""')" == "${probe}" ]]; then
        return 0
      fi
      sleep 0.2
    done
  done
  echo "capture loop never recorded a warm-up copy" >&2
  return 1
}

step "wait for the capture loop's first tick"
prime_capture wl-copy

step "capture: wl-copy -> daemon -> nagori list"
MARKER="nagori e2e marker $(date -u +%Y%m%dT%H%M%SZ) ${RANDOM}${RANDOM}"
printf %s "${MARKER}" | wl-copy

ENTRY_JSON=""
ENTRY_ID=""
deadline=$(( $(date +%s) + 15 ))
while (( $(date +%s) < deadline )); do
  if ENTRY_JSON="$(run_cli list --limit 1 --json 2> "${CLI_ERR}")"; then
    if [[ -n "${ENTRY_JSON}" ]] \
      && [[ "$(printf %s "${ENTRY_JSON}" | jq -r '.[0].text // .[0].preview // ""')" == "${MARKER}" ]]; then
      ENTRY_ID="$(printf %s "${ENTRY_JSON}" | jq -r '.[0].id')"
      break
    fi
  fi
  sleep 0.2
done

if [[ -z "${ENTRY_ID}" ]]; then
  echo "capture failed; latest entry was:" >&2
  echo "${ENTRY_JSON}" >&2
  exit 1
fi
echo "captured id=${ENTRY_ID}"

SENSITIVITY="$(printf %s "${ENTRY_JSON}" | jq -r '.[0].sensitivity')"
if [[ "${SENSITIVITY}" != "Public" ]]; then
  echo "expected Public sensitivity, got ${SENSITIVITY}" >&2
  exit 1
fi

step "search: full-text hits the captured entry"
SEARCH_HITS="$(run_cli search 'nagori e2e marker' --limit 5 --json | jq --arg id "${ENTRY_ID}" '[.[] | select(.id == $id)] | length')"
if [[ "${SEARCH_HITS}" != "1" ]]; then
  echo "search did not return the captured entry (hits=${SEARCH_HITS})" >&2
  run_cli search 'nagori e2e marker' --limit 5 --json >&2 || true
  exit 1
fi

step "copy: nagori copy -> wl-paste returns the original text"
# Overwrite the selection with a sentinel so a no-op `copy` would be visible.
printf %s "sentinel-not-the-marker" | wl-copy
run_cli copy "${ENTRY_ID}" >/dev/null

PASTED=""
deadline=$(( $(date +%s) + 5 ))
while (( $(date +%s) < deadline )); do
  PASTED="$(wl-paste --no-newline 2>/dev/null || true)"
  [[ "${PASTED}" == "${MARKER}" ]] && break
  sleep 0.1
done
if [[ "${PASTED}" != "${MARKER}" ]]; then
  echo "wl-paste did not return the marker after copy" >&2
  echo "  expected: ${MARKER}" >&2
  echo "  actual:   ${PASTED}" >&2
  exit 1
fi

step "copy: the daemon does not record its own write"
# Recording it would move the copied entry back to the top of the history.
latest_is() {
  [[ "$(run_cli list --limit 1 --json 2> "${CLI_ERR}" \
    | jq -r '.[0].text // .[0].preview // ""')" == "$1" ]]
}
NEWER="nagori e2e newer ${RANDOM}${RANDOM}"
printf %s "${NEWER}" | wl-copy
wait_for "the newer copy" latest_is "${NEWER}"
run_cli copy "${ENTRY_ID}" >/dev/null
# Ten capture ticks.
sleep 2
if ! latest_is "${NEWER}"; then
  echo "the daemon recorded its own clipboard write" >&2
  exit 1
fi
# The next copy from another app is still recorded.
AFTER_OWN="nagori e2e after own write ${RANDOM}${RANDOM}"
printf %s "${AFTER_OWN}" | wl-copy
wait_for "a copy after the daemon's own write" latest_is "${AFTER_OWN}"

step "paste: refused by default on Linux Wayland"
# Linux auto-paste is opt-in (`NAGORI_LINUX_AUTO_PASTE=1`): Wayland cannot
# confirm which surface receives the synthesised Ctrl+V after the palette
# hides, so the default daemon must refuse before spawning `wtype`. The
# capability report and the paste error share one reason string; check both
# surfaces so they cannot drift apart. The copy half still has to land —
# the runtime deliberately keeps the clipboard write even when synthesis
# is refused, so the user can paste manually.
AUTO_PASTE_STATUS="$(run_cli capabilities --json | jq -r '.auto_paste.status')"
if [[ "${AUTO_PASTE_STATUS}" != "unsupported" ]]; then
  echo "expected auto_paste.status=unsupported without the opt-in, got ${AUTO_PASTE_STATUS}" >&2
  exit 1
fi
printf %s "sentinel-before-refused-paste" | wl-copy
if run_cli paste "${ENTRY_ID}" >/dev/null 2> "${CLI_ERR}"; then
  echo "'nagori paste' succeeded without NAGORI_LINUX_AUTO_PASTE=1" >&2
  exit 1
fi
if ! grep -q "NAGORI_LINUX_AUTO_PASTE=1" "${CLI_ERR}"; then
  echo "'nagori paste' refusal did not mention the opt-in; stderr was:" >&2
  cat "${CLI_ERR}" >&2
  exit 1
fi
PASTED=""
deadline=$(( $(date +%s) + 5 ))
while (( $(date +%s) < deadline )); do
  PASTED="$(wl-paste --no-newline 2>/dev/null || true)"
  [[ "${PASTED}" == "${MARKER}" ]] && break
  sleep 0.1
done
if [[ "${PASTED}" != "${MARKER}" ]]; then
  echo "refused 'nagori paste' did not keep the copy half (selection should hold the marker)" >&2
  echo "  expected: ${MARKER}" >&2
  echo "  actual:   ${PASTED}" >&2
  exit 1
fi
: > "${CLI_ERR}"

step "paste: opted-in daemon -> selection rewritten + wtype exits cleanly"
# Restart the daemon with the opt-in so the platform PasteController is
# `LinuxPasteController` in `Unverified` mode, which shells out to `wtype`
# (-> `zwp_virtual_keyboard_v1`). sway --headless exposes the protocol, so
# the keystroke succeeds even though there is no text target. We verify
# the observable half: the capability row now only gates on the external
# tool, the selection is rewritten to the marker, and the CLI exits 0
# (meaning the wtype invocation returned Ok).
if command -v wtype >/dev/null 2>&1; then
  stop_daemon
  start_daemon NAGORI_LINUX_AUTO_PASTE=1

  AUTO_PASTE_STATUS="$(run_cli capabilities --json | jq -r '.auto_paste.status')"
  if [[ "${AUTO_PASTE_STATUS}" != "requires_external_tool" ]]; then
    echo "expected auto_paste.status=requires_external_tool with the opt-in, got ${AUTO_PASTE_STATUS}" >&2
    exit 1
  fi

  printf %s "sentinel-before-paste" | wl-copy
  run_cli paste "${ENTRY_ID}" >/dev/null

  PASTED=""
  deadline=$(( $(date +%s) + 5 ))
  while (( $(date +%s) < deadline )); do
    PASTED="$(wl-paste --no-newline 2>/dev/null || true)"
    [[ "${PASTED}" == "${MARKER}" ]] && break
    sleep 0.1
  done
  if [[ "${PASTED}" != "${MARKER}" ]]; then
    echo "'nagori paste' did not rewrite the selection to the marker" >&2
    echo "  expected: ${MARKER}" >&2
    echo "  actual:   ${PASTED}" >&2
    exit 1
  fi
else
  echo "wtype not on PATH; skipping opted-in auto-paste round-trip"
fi

step "pin / unpin round-trip"
run_cli pin "${ENTRY_ID}" >/dev/null
PINNED_HITS="$(run_cli list --pinned --json | jq --arg id "${ENTRY_ID}" '[.[] | select(.id == $id)] | length')"
if [[ "${PINNED_HITS}" != "1" ]]; then
  echo "pinned list did not contain the entry" >&2
  exit 1
fi
run_cli unpin "${ENTRY_ID}" >/dev/null
PINNED_HITS_AFTER="$(run_cli list --pinned --json | jq --arg id "${ENTRY_ID}" '[.[] | select(.id == $id)] | length')"
if [[ "${PINNED_HITS_AFTER}" != "0" ]]; then
  echo "unpin did not remove the entry from pinned list" >&2
  exit 1
fi

step "delete tombstones the entry"
run_cli delete "${ENTRY_ID}" >/dev/null
REMAINING="$(run_cli list --limit 50 --json | jq --arg id "${ENTRY_ID}" '[.[] | select(.id == $id)] | length')"
if [[ "${REMAINING}" != "0" ]]; then
  echo "deleted entry still present in list" >&2
  exit 1
fi

# Each wl-copy bumps the wl_data_control selection generation, so the daemon
# stores even repeated text as distinct entries. The capture loop only sees
# whichever value happens to be on the selection at poll time though, so push
# markers one at a time and confirm each one has landed before pushing the
# next; otherwise CI scheduling jitter could silently drop intermediate markers.
push_and_wait() {
  local marker="$1"
  printf %s "${marker}" | wl-copy
  local deadline=$(( $(date +%s) + 10 ))
  while (( $(date +%s) < deadline )); do
    if run_cli list --limit 1 --json 2> "${CLI_ERR}" \
      | jq -e --arg t "${marker}" '.[0] | (.text // .preview) == $t' >/dev/null; then
      return 0
    fi
    sleep 0.1
  done
  echo "marker did not land at top of list: ${marker}" >&2
  return 1
}

step "multi-copy ordering newest-first"
ORDER_SUFFIX="$(date -u +%Y%m%dT%H%M%SZ)-${RANDOM}${RANDOM}"
MARKER_A="nagori e2e order A ${ORDER_SUFFIX}"
MARKER_B="nagori e2e order B ${ORDER_SUFFIX}"
MARKER_C="nagori e2e order C ${ORDER_SUFFIX}"
push_and_wait "${MARKER_A}"
push_and_wait "${MARKER_B}"
push_and_wait "${MARKER_C}"

ORDER_JSON=""
TOP3=""
EXPECTED_TOP3="${MARKER_C}"$'\t'"${MARKER_B}"$'\t'"${MARKER_A}"
deadline=$(( $(date +%s) + 15 ))
while (( $(date +%s) < deadline )); do
  if ORDER_JSON="$(run_cli list --limit 5 --json 2> "${CLI_ERR}")"; then
    TOP3="$(printf %s "${ORDER_JSON}" | jq -r '.[0:3] | map(.text // .preview // "") | @tsv')"
    [[ "${TOP3}" == "${EXPECTED_TOP3}" ]] && break
  fi
  sleep 0.2
done
if [[ "${TOP3}" != "${EXPECTED_TOP3}" ]]; then
  echo "ordering check failed; top 3 entries were:" >&2
  printf %s "${ORDER_JSON}" | jq -r '.[0:3] | map(.text // .preview // "")' >&2 || true
  exit 1
fi

step "copy back the oldest of the three"
ENTRY_A="$(printf %s "${ORDER_JSON}" | jq --arg t "${MARKER_A}" -r 'first(.[] | select((.text // .preview) == $t)) | .id')"
if [[ -z "${ENTRY_A}" || "${ENTRY_A}" == "null" ]]; then
  echo "could not resolve id for marker A" >&2
  exit 1
fi
printf %s "sentinel-not-marker-A" | wl-copy
run_cli copy "${ENTRY_A}" >/dev/null

PASTED=""
deadline=$(( $(date +%s) + 5 ))
while (( $(date +%s) < deadline )); do
  PASTED="$(wl-paste --no-newline 2>/dev/null || true)"
  [[ "${PASTED}" == "${MARKER_A}" ]] && break
  sleep 0.1
done
if [[ "${PASTED}" != "${MARKER_A}" ]]; then
  echo "older-entry copy-back did not return marker A" >&2
  echo "  expected: ${MARKER_A}" >&2
  echo "  actual:   ${PASTED}" >&2
  exit 1
fi

step "file-list round-trip via text/uri-list"
# Include a space in one filename so the daemon's `Url::from_file_path`
# re-serialisation has to percent-encode it on copy-back. The unit test
# already proves the encoder, but exercising the daemon's full
# parse → store → re-serialise loop with a non-ASCII-safe path catches
# regressions where someone normalises paths and loses the encoding.
URI_FILE_A="${WORK_DIR}/uri test-a.txt"
URI_FILE_B="${WORK_DIR}/uri-test-b.txt"
printf "first"  > "${URI_FILE_A}"
printf "second" > "${URI_FILE_B}"
# RFC 2483 requires URIs in a uri-list to be valid URIs, so the space
# in URI_FILE_A is percent-encoded on the way in.
URI_A_ENCODED="${URI_FILE_A// /%20}"
URI_B_ENCODED="${URI_FILE_B// /%20}"
# Offer the paths as RFC 2483 file:// URIs under a single text/uri-list
# MIME advertisement. wl-copy with `--type` offers only the requested
# type, so the daemon's text-priority path cannot accidentally pick up
# a fallback plain-text rep — the entry's content kind has to be
# FileList for the test to pass.
printf 'file://%s\r\nfile://%s\r\n' "${URI_A_ENCODED}" "${URI_B_ENCODED}" \
  | wl-copy --type text/uri-list

URI_ENTRY_ID=""
URI_LIST_JSON=""
deadline=$(( $(date +%s) + 15 ))
while (( $(date +%s) < deadline )); do
  if URI_LIST_JSON="$(run_cli list --limit 1 --json 2> "${CLI_ERR}")"; then
    KIND="$(printf %s "${URI_LIST_JSON}" | jq -r '.[0].kind // ""')"
    HAS_URI="$(printf %s "${URI_LIST_JSON}" \
      | jq -r '[.[0].representation_summary[] | select(.mime_type == "text/uri-list")] | length')"
    if [[ "${KIND}" == "FileList" && "${HAS_URI}" == "1" ]]; then
      URI_ENTRY_ID="$(printf %s "${URI_LIST_JSON}" | jq -r '.[0].id')"
      break
    fi
  fi
  sleep 0.2
done
if [[ -z "${URI_ENTRY_ID}" ]]; then
  echo "file-list capture failed; latest entry was:" >&2
  printf %s "${URI_LIST_JSON}" >&2 || true
  exit 1
fi
echo "captured file-list id=${URI_ENTRY_ID}"

# Overwrite the selection with plain text so wl-paste --type text/uri-list
# would fail if nagori copy were a no-op.
printf %s "not-a-uri-list" | wl-copy
run_cli copy "${URI_ENTRY_ID}" >/dev/null

PASTED_URI=""
deadline=$(( $(date +%s) + 5 ))
while (( $(date +%s) < deadline )); do
  PASTED_URI="$(wl-paste --type text/uri-list 2>/dev/null || true)"
  if [[ "${PASTED_URI}" == *"file://${URI_A_ENCODED}"* \
     && "${PASTED_URI}" == *"file://${URI_B_ENCODED}"* ]]; then
    break
  fi
  sleep 0.1
done
if [[ "${PASTED_URI}" != *"file://${URI_A_ENCODED}"* \
   || "${PASTED_URI}" != *"file://${URI_B_ENCODED}"* ]]; then
  echo "wl-paste text/uri-list did not include both file paths" >&2
  echo "  expected substrings: file://${URI_A_ENCODED}, file://${URI_B_ENCODED}" >&2
  echo "  actual:              ${PASTED_URI}" >&2
  exit 1
fi

step "image round-trip via image/png"
# Tiny 1x1 RGBA PNG fixture, base64-inlined so we don't keep a binary
# artefact in the tree. Decodes to 70 bytes starting with the
# `89 50 4e 47 0d 0a 1a 0a` signature the daemon's MIME magic check
# requires.
IMAGE_FIXTURE="${WORK_DIR}/fixture.png"
base64 -d > "${IMAGE_FIXTURE}" <<'PNG_B64'
iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+P+/HgAFhAJ/wlseKgAAAABJRU5ErkJggg==
PNG_B64

EXPECTED_PNG_SHA="$(sha256sum "${IMAGE_FIXTURE}" | awk '{ print $1 }')"
wl-copy --type image/png < "${IMAGE_FIXTURE}"

IMAGE_ENTRY_ID=""
IMAGE_LIST_JSON=""
deadline=$(( $(date +%s) + 15 ))
while (( $(date +%s) < deadline )); do
  if IMAGE_LIST_JSON="$(run_cli list --limit 1 --json 2> "${CLI_ERR}")"; then
    KIND="$(printf %s "${IMAGE_LIST_JSON}" | jq -r '.[0].kind // ""')"
    HAS_PNG="$(printf %s "${IMAGE_LIST_JSON}" \
      | jq -r '[.[0].representation_summary[] | select(.mime_type == "image/png")] | length')"
    if [[ "${KIND}" == "Image" && "${HAS_PNG}" == "1" ]]; then
      IMAGE_ENTRY_ID="$(printf %s "${IMAGE_LIST_JSON}" | jq -r '.[0].id')"
      break
    fi
  fi
  sleep 0.2
done
if [[ -z "${IMAGE_ENTRY_ID}" ]]; then
  echo "image capture failed; latest entry was:" >&2
  printf %s "${IMAGE_LIST_JSON}" >&2 || true
  exit 1
fi
echo "captured image id=${IMAGE_ENTRY_ID}"

# Sentinel text overwrite — same reason as the file-list step.
printf %s "not-an-image" | wl-copy
run_cli copy "${IMAGE_ENTRY_ID}" >/dev/null

PASTED_PNG="${WORK_DIR}/pasted.png"
PASTED_PNG_SHA=""
deadline=$(( $(date +%s) + 5 ))
while (( $(date +%s) < deadline )); do
  # Land the wl-paste bytes in a file first so a transient `NoMimeType`
  # (sentinel still on the selection, or wl-clipboard still wiring up
  # the new offer) doesn't break the `sha256sum` pipeline under
  # `set -euo pipefail` and abort the script mid-retry.
  if wl-paste --type image/png > "${PASTED_PNG}" 2>/dev/null; then
    PASTED_PNG_SHA="$(sha256sum "${PASTED_PNG}" | awk '{ print $1 }')"
    [[ "${PASTED_PNG_SHA}" == "${EXPECTED_PNG_SHA}" ]] && break
  fi
  sleep 0.1
done
if [[ "${PASTED_PNG_SHA}" != "${EXPECTED_PNG_SHA}" ]]; then
  echo "wl-paste image/png did not return the original PNG bytes" >&2
  echo "  expected sha256: ${EXPECTED_PNG_SHA}" >&2
  echo "  actual sha256:   ${PASTED_PNG_SHA}" >&2
  exit 1
fi

step "paste-once offer is captured, not consumed by change detection"
# `wl-copy --paste-once` serves exactly one request and then clears the
# selection. Change detection follows selection events and never requests a
# body, so the capture read is the only request and it gets the text. A
# detector that fetched bodies to notice changes would spend the single serve
# itself and leave the capture read with an empty clipboard.
PASTE_ONCE_MARKER="nagori e2e paste-once $(date -u +%Y%m%dT%H%M%SZ)-${RANDOM}${RANDOM}"
push_and_wait_once() {
  printf %s "$1" | wl-copy --paste-once
  local deadline=$(( $(date +%s) + 10 ))
  while (( $(date +%s) < deadline )); do
    if run_cli list --limit 1 --json 2> "${CLI_ERR}" \
      | jq -e --arg t "$1" '.[0] | (.text // .preview) == $t' >/dev/null; then
      return 0
    fi
    sleep 0.1
  done
  echo "paste-once marker was not captured: $1" >&2
  return 1
}
push_and_wait_once "${PASTE_ONCE_MARKER}"

step "large images that share their first megabytes are distinct captures"
# Two screenshots-sized payloads that are byte-identical for their first
# 2 MiB and differ only in the last byte. Each copy is a new selection, so
# both land as separate image entries regardless of how much of the body a
# fingerprint would have looked at. PNG decoders stop at IEND, so the
# trailing bytes keep the fixture a valid PNG.
LARGE_PNG_A="${WORK_DIR}/large-a.png"
LARGE_PNG_B="${WORK_DIR}/large-b.png"
{ cat "${IMAGE_FIXTURE}"; head -c $(( 2 * 1024 * 1024 )) /dev/zero; printf 'A'; } > "${LARGE_PNG_A}"
{ cat "${IMAGE_FIXTURE}"; head -c $(( 2 * 1024 * 1024 )) /dev/zero; printf 'B'; } > "${LARGE_PNG_B}"

top_image_id() {
  run_cli list --limit 1 --json 2> "${CLI_ERR}" \
    | jq -r '.[0] | select(.kind == "Image") | .id' || true
}
wait_for_new_top_image() {
  local previous="$1"
  local deadline=$(( $(date +%s) + 15 ))
  local id=""
  while (( $(date +%s) < deadline )); do
    id="$(top_image_id)"
    if [[ -n "${id}" && "${id}" != "${previous}" ]]; then
      printf %s "${id}"
      return 0
    fi
    sleep 0.2
  done
  echo "no new image entry reached the top of the list (previous=${previous})" >&2
  return 1
}

wl-copy --type image/png < "${LARGE_PNG_A}"
LARGE_A_ID="$(wait_for_new_top_image "${IMAGE_ENTRY_ID}")"
wl-copy --type image/png < "${LARGE_PNG_B}"
LARGE_B_ID="$(wait_for_new_top_image "${LARGE_A_ID}")"
echo "captured large images a=${LARGE_A_ID} b=${LARGE_B_ID}"

step "graceful shutdown via daemon stop"
stop_daemon

echo "e2e ok"
