#!/usr/bin/env bash
# Checks that a commit may be released. Used by .github/workflows/release.yaml,
# and runnable by hand before pushing a tag:
#
#   scripts/check-release-commit.sh main   <sha>   # is the commit on main?
#   scripts/check-release-commit.sh checks <sha>   # did CI and the E2E runs pass?
#
# `checks` waits for runs that are still going, so a tag can be pushed right
# after a merge. Needs `gh` (authenticated) with read access to Actions.
set -euo pipefail

REPO="${GITHUB_REPOSITORY:-mhiro2/nagori}"
WORKFLOWS=(ci.yaml e2e-linux.yaml e2e-macos.yaml e2e-windows.yaml)
WAIT_SECONDS="${RELEASE_CHECK_WAIT_SECONDS:-3600}"
APPEAR_SECONDS="${RELEASE_CHECK_APPEAR_SECONDS:-300}"
POLL_SECONDS="${RELEASE_CHECK_POLL_SECONDS:-30}"

fail() {
  echo "::error::$*" >&2
  exit 1
}

fail_missing() {
  local hint="tag the commit main was pushed at, not one inside a merged branch"
  # The only one with a path filter, and the only one that can be started by hand.
  [[ "$1" != e2e-linux.yaml ]] ||
    hint="the push touched none of its paths; run 'gh workflow run $1 --ref <tag>', then re-run this job"
  fail "$1 has no run for $2: ${hint}"
}

check_main() {
  local sha="$1" status
  # "behind" means main already contains the commit.
  status="$(gh api "repos/${REPO}/compare/main...${sha}" --jq .status)" ||
    fail "could not compare ${sha} with main"
  case "${status}" in
    identical | behind) echo "${sha} is on main" ;;
    *) fail "${sha} is not on main (${status}); release only merged commits" ;;
  esac
}

# Print "<status> <conclusion> <url>" of the newest run of a workflow for the
# commit, or "missing". Pull request runs are left out: they test a merge
# preview, not this commit.
latest_run() {
  local workflow="$1" sha="$2"
  gh api "repos/${REPO}/actions/workflows/${workflow}/runs?head_sha=${sha}&per_page=100" \
    --jq '[.workflow_runs[] | select(.event != "pull_request")]
      | sort_by(.created_at) | last
      | if . == null then "missing"
        else "\(.status) \(.conclusion // "none") \(.html_url)" end'
}

check_runs() {
  local sha="$1" started=${SECONDS} workflow run status conclusion url elapsed
  local pending=("${WORKFLOWS[@]}") next
  while :; do
    elapsed=$((SECONDS - started))
    next=()
    for workflow in "${pending[@]}"; do
      run="$(latest_run "${workflow}" "${sha}")" || run="unknown"
      read -r status conclusion url <<<"${run}"
      case "${status}" in
        completed)
          [[ "${conclusion}" == success ]] ||
            fail "${workflow} ended with '${conclusion}': ${url} — re-run it, then re-run this job"
          echo "${workflow}: success ${url}"
          ;;
        missing)
          ((elapsed < APPEAR_SECONDS)) ||
            fail_missing "${workflow}" "${sha}"
          next+=("${workflow}")
          ;;
        *) next+=("${workflow}") ;;
      esac
    done
    ((${#next[@]} > 0)) || break
    pending=("${next[@]}")
    ((elapsed < WAIT_SECONDS)) || fail "gave up waiting for: ${pending[*]}"
    echo "waiting for: ${pending[*]}"
    sleep "${POLL_SECONDS}"
  done
}

[[ $# -eq 2 && "$2" =~ ^[0-9a-f]{40}$ ]] || fail "usage: $0 main|checks <full commit sha>"
case "$1" in
  main) check_main "$2" ;;
  checks) check_runs "$2" ;;
  *) fail "unknown check '$1'" ;;
esac
