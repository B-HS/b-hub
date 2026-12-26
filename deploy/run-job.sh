#!/usr/bin/env bash
# Asks the hub to run a job and shows what it answered. The hub finishes the job even when this gives up waiting.
# Usage: HUB_ORIGIN=https://hub.example.com run-job.sh <part>/<job> [--dry-run]
# cron.conf next to this script has the secret, so that it does not show up among the processes: header = "Authorization: Bearer <CRON_SECRET>"
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

usage() {
    echo 'Usage: HUB_ORIGIN=<address> run-job.sh <part>/<job> [--dry-run]' >&2
    exit 1
}

[[ $# -ge 1 && $# -le 2 && -n ${HUB_ORIGIN:-} && $1 =~ ^[a-z0-9-]+/[a-z0-9-]+$ ]] || usage
query=''
if [[ $# -eq 2 ]]; then
    [[ $2 == --dry-run ]] || usage
    query='?dryRun=true'
fi

status=0
answer=$(curl --config cron.conf --silent --show-error --fail-with-body --max-time 290 --request POST "$HUB_ORIGIN/api/jobs/$1$query" 2>&1) || status=$?
echo "$1$query: $answer"
# Something else than the hub may have answered, such as a redirect.
if [[ $status -eq 0 && $answer != '{"success":true,'* ]]; then status=1; fi
exit "$status"
