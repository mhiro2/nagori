#!/usr/bin/env bash
# Check that a daemon without an Accessibility grant, with the fail-closed
# protection left on, keeps ordinary copies and drops protected ones.
#
# `scripts/e2e-macos.sh` turns the fail-closed protection off to exercise the
# rest of the pipeline, so passing there says nothing about it. Here nothing is
# turned off: launchd starts the daemon, which makes the daemon answer for its
# own permissions instead of inheriting this shell's. Without an Accessibility
# grant of its own it judges copies by the system's secure keyboard input state,
# which a helper switches on and off the way a password field does. A missing
# grant must not count as an Accessibility outage, or the protection would hold
# every copy; that only shows while it is on.
#
# Not covered: holding copies while a *granted* Accessibility keeps failing.
# Nothing here can make it fail, so the capture loop's own tests inject that.
#
# Usage:
#   scripts/e2e-macos-fail-closed.sh
#   NAGORI_E2E_BIN=/path/to/nagori scripts/e2e-macos-fail-closed.sh
#
# It copies markers to the real clipboard: quit any running Nagori first, or
# they end up in its history.
set -euo pipefail

if [[ "$(uname)" != "Darwin" ]]; then
  echo "e2e-macos-fail-closed.sh: this script is macOS-only" >&2
  exit 2
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${NAGORI_E2E_BIN:-${REPO_ROOT}/target/release/nagori}"
if [[ ! -x "${BIN}" ]]; then
  echo "e2e-macos-fail-closed.sh: nagori binary not found at ${BIN}" >&2
  echo "  hint: cargo build --release -p nagori-cli" >&2
  exit 2
fi

WORK_DIR="$(mktemp -d -t nagori-e2e-fc.XXXXXX)"
SOCKET="${WORK_DIR}/nagori.sock"
STORE_DIR="${WORK_DIR}/store"
DAEMON_LOG="${WORK_DIR}/daemon.log"
CLI_ERR="${WORK_DIR}/cli.err"
RESTORE_CLIPBOARD="${WORK_DIR}/clipboard.bak"
LABEL="com.mhiro2.nagori.e2e-fail-closed.$$"
DOMAIN="gui/$(id -u)"
PLIST="${WORK_DIR}/${LABEL}.plist"
SECURE_INPUT_PID=""
CLIPBOARD_SAVED=0

# Keep the IPC token file out of the real app-data directory; the daemon gets
# the same HOME through its launchd job below.
export HOME="${WORK_DIR}/home"
mkdir -p "${HOME}/Library/Application Support/nagori" "${STORE_DIR}"

if pbpaste > "${RESTORE_CLIPBOARD}" 2>/dev/null; then
  CLIPBOARD_SAVED=1
fi

cleanup() {
  local rc=$?
  if [[ -n "${SECURE_INPUT_PID}" ]]; then
    kill "${SECURE_INPUT_PID}" 2>/dev/null || true
    wait "${SECURE_INPUT_PID}" 2>/dev/null || true
  fi
  launchctl bootout "${DOMAIN}/${LABEL}" 2>/dev/null || true
  if [[ "${CI:-}" != "true" ]] && (( CLIPBOARD_SAVED == 1 )); then
    pbcopy < "${RESTORE_CLIPBOARD}" 2>/dev/null || true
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

fail() { echo "$*" >&2; exit 1; }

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

latest_is() {
  [[ "$(run_cli list --limit 1 --json 2> "${CLI_ERR}" \
    | jq -r '.[0].text // .[0].preview // ""')" == "$1" ]]
}

# Copy `$1` and wait until it is the newest entry.
copy_and_expect() {
  local deadline=$(( $(date +%s) + 10 ))
  printf %s "$1" | pbcopy
  while (( $(date +%s) < deadline )); do
    if latest_is "$1"; then return 0; fi
    sleep 0.1
  done
  return 1
}

# Fail with `$2` if `$1` can be reached from the CLI or read out of any store
# file. A lookup that does not work proves nothing, so it fails the run too.
assert_not_recorded() {
  local listed found rc=0
  listed="$(run_cli list --limit 200 --include-sensitive --json 2> "${CLI_ERR}" \
    | jq --arg t "$1" 'any(.[]; ((.text // "") + (.preview // "")) | contains($t))')" \
    || fail "could not list the history"
  [[ "${listed}" == "false" ]] || fail "$2 (listed: ${listed:-no answer})"
  found="$(run_cli search "$1" --limit 5 --json 2> "${CLI_ERR}" | jq 'length')" \
    || fail "could not search the history"
  [[ "${found}" == "0" ]] || fail "$2 (search hits: ${found:-no answer})"
  grep -aqrF -- "$1" "${STORE_DIR}" || rc=$?
  case "${rc}" in
    0) fail "$2 (found in a store file)" ;;
    1) ;;
    *) fail "could not read the store files" ;;
  esac
}

step "build the secure keyboard input helper"
cat > "${WORK_DIR}/secure_input.swift" <<'SWIFT'
import Carbon
import Foundation
// The state is session-wide and ends with the process that switched it on.
guard EnableSecureEventInput() == noErr, IsSecureEventInputEnabled() else {
    FileHandle.standardError.write(Data("secure keyboard input stayed off\n".utf8))
    exit(1)
}
FileManager.default.createFile(atPath: CommandLine.arguments[1], contents: nil)
Thread.sleep(forTimeInterval: 60)
SWIFT
swiftc -o "${WORK_DIR}/secure_input" "${WORK_DIR}/secure_input.swift"

step "start daemon through launchd"
plutil -create xml1 "${PLIST}"
plutil -insert Label -string "${LABEL}" "${PLIST}"
plutil -insert ProgramArguments -array "${PLIST}"
for argument in "${BIN}" --ipc "${SOCKET}" --db "${STORE_DIR}/nagori.sqlite" \
  daemon run --capture-interval-ms 200 --maintenance-interval-min 60; do
  plutil -insert ProgramArguments -string "${argument}" -append "${PLIST}"
done
plutil -insert EnvironmentVariables -dictionary "${PLIST}"
plutil -insert EnvironmentVariables.HOME -string "${HOME}" "${PLIST}"
# Said outright, so a value set for the whole login session cannot reach the
# daemon and switch off what this run is about.
plutil -insert EnvironmentVariables.NAGORI_DISABLE_SECURE_FOCUS_FAIL_CLOSED \
  -string 0 "${PLIST}"
plutil -insert RunAtLoad -bool true "${PLIST}"
plutil -insert StandardOutPath -string "${DAEMON_LOG}" "${PLIST}"
plutil -insert StandardErrorPath -string "${DAEMON_LOG}" "${PLIST}"
launchctl bootstrap "${DOMAIN}" "${PLIST}"

wait_for "ipc socket" test -S "${SOCKET}"
wait_for "daemon health" run_cli daemon status >/dev/null

ACCESSIBILITY="$(run_cli doctor --json \
  | jq -r '.permissions[] | select(.kind == "Accessibility") | .state')"
echo "accessibility=${ACCESSIBILITY}"
case "${ACCESSIBILITY}" in
  Denied | NotDetermined) ;;
  *) fail "this run needs a daemon known to have no Accessibility grant, got '${ACCESSIBILITY}'" ;;
esac

step "wait for the capture loop's first tick"
# The first clipboard the loop sees only seeds its baseline.
primed=0
for attempt in 1 2 3 4 5; do
  if copy_and_expect "nagori e2e warm-up ${attempt} ${RANDOM}"; then
    primed=1
    break
  fi
done
(( primed == 1 )) || fail "capture loop never recorded a warm-up copy"

step "ordinary copies keep being recorded"
# Past the three failures after which an Accessibility outage holds copies.
for n in 1 2 3 4 5 6; do
  copy_and_expect "nagori e2e ordinary ${n} ${RANDOM}${RANDOM}" \
    || fail "ordinary copy ${n} was not recorded"
done
[[ "$(run_cli daemon status --json | jq -r '.ok')" == "true" ]] \
  || fail "daemon reports a problem while ordinary copies are recorded"

step "a copy under secure keyboard input is never recorded"
PROTECTED="nagori-e2e-protected-${RANDOM}${RANDOM}"
"${WORK_DIR}/secure_input" "${WORK_DIR}/secure_input.on" &
SECURE_INPUT_PID=$!
wait_for "secure keyboard input" test -e "${WORK_DIR}/secure_input.on"
printf %s "${PROTECTED}" | pbcopy
# The skip reason is what proves the daemon saw this copy and refused it.
wait_for "the protected copy to be skipped" \
  grep -qE "capture_skipped reason=secure_field($|[^_])" "${DAEMON_LOG}"
assert_not_recorded "${PROTECTED}" "a protected copy was recorded"

step "leaving the protected field does not bring the copy back"
kill "${SECURE_INPUT_PID}"
wait "${SECURE_INPUT_PID}" 2>/dev/null || true
SECURE_INPUT_PID=""
sleep 2
assert_not_recorded "${PROTECTED}" "a protected copy was recorded after the field lost focus"

step "ordinary copies are recorded again"
copy_and_expect "nagori e2e after ${RANDOM}${RANDOM}" \
  || fail "copies stayed blocked after secure keyboard input ended"
assert_not_recorded "${PROTECTED}" "a later copy exposed the protected one"

step "graceful shutdown via daemon stop"
run_cli daemon stop >/dev/null
wait_for "the daemon to exit" test ! -S "${SOCKET}"

echo "e2e (fail-closed) ok"
