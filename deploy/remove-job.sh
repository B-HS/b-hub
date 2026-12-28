#!/usr/bin/env bash
# Takes the lines that start one job out of the crontab of whoever runs this, for a job that the hub does not have any more.
# Usage: remove-job.sh <part>/<job> [--dry-run]
# Every other line stays as it is, comments included. The crontab from before is kept in a file.
set -euo pipefail

usage() {
    echo 'Usage: remove-job.sh <part>/<job> [--dry-run]' >&2
    exit 1
}

[[ $# -ge 1 && $# -le 2 && $1 =~ ^[a-z0-9-]+/[a-z0-9-]+$ && ${2:---dry-run} == --dry-run ]] || usage
job=$1

# A crontab may hold secrets.
umask 077
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
crontab -l > "$work/before" || { echo '이 계정의 crontab 을 읽지 못했습니다. 정기 작업을 넣은 계정으로 실행해 주세요.' >&2; exit 1; }

awk -v job="$job" -v kept="$work/after" -v removed="$work/removed" '
    BEGIN { printf "" > kept; printf "" > removed }
    $0 !~ /^[ \t]*#/ && $0 ~ ("(^|[^a-z0-9-])" job "([^a-z0-9-]|$)") { print > removed; next }
    { print > kept }
' "$work/before"

if [[ ! -s $work/removed ]]; then
    echo "crontab 에 $job 의 줄이 없습니다. 아무것도 바꾸지 않았습니다."
    exit 0
fi
echo '지울 줄:'
cat "$work/removed"
if [[ $# -eq 2 ]]; then
    echo '확인만 했습니다. 아무것도 바꾸지 않았습니다.'
    exit 0
fi

backup="$HOME/crontab-$(date +%Y%m%d-%H%M%S).txt"
cp "$work/before" "$backup"
crontab "$work/after"
echo "지웠습니다. 나머지 $(wc -l < "$work/after")줄은 그대로입니다."
echo "되돌리기: crontab $backup"
