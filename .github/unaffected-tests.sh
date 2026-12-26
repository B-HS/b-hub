#!/usr/bin/env bash
# Prints what cargo test may skip: the tests of applications that nothing has changed for since the last check of this branch that passed.
# Applications do not use each other (src/domain.rs tests that), so only shared code can break one that was not touched.
set -euo pipefail

APPLICATIONS=(luck lazy iidx trip rbms)

[[ $GITHUB_EVENT_NAME == push && $GITHUB_REF_TYPE == branch ]] || exit 0
base=$(gh api --method GET "repos/$GITHUB_REPOSITORY/actions/runs" -f branch="$GITHUB_REF_NAME" -f status=success -f event=push -F per_page=50 \
    --jq '[.workflow_runs[] | select(.path == ".github/workflows/check.yml")][0].head_sha // ""')
[[ -n $base ]] || exit 0
# Only the clone of a workflow lacks the commit. Anywhere else, fetching it like this would cut off the history.
git cat-file -e "$base^{commit}" 2> /dev/null || git fetch --quiet --depth=1 origin "$base" || exit 0

changed=()
while read -r file; do
    case $file in
        docs/* | *.md) ;;
        *)
            if [[ $file =~ ^(src|src/routes|assets|tools/compare/golden)/(luck|lazy|iidx|trip|rbms)(/|\.rs$) ]]; then
                changed+=("${BASH_REMATCH[2]}")
            else
                echo "everything is tested, because of $file" >&2
                exit 0
            fi
            ;;
    esac
done < <(git diff --name-only "$base" HEAD)

for application in "${APPLICATIONS[@]}"; do
    [[ " ${changed[*]:-} " == *" $application "* ]] || printf -- '--skip %s:: ' "$application"
done
echo "tested since $base: the shared code and ${changed[*]:-no application}" >&2
