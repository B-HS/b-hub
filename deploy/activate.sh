#!/usr/bin/env bash
# Replaces the running hub.
# Usage: activate.sh load < image.tar.gz, activate.sh migrate [arguments], or activate.sh rollback
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
umask 077

TEST_DATABASE=hub_test
[[ -s database.env ]] || grep '^DATABASE_URL=' .env > database.env
if ! grep -qE "^DATABASE_URL=mysql://$TEST_DATABASE:[^@/?]+@[^@/?]+/$TEST_DATABASE$" database.env; then
    echo "database.env does not name both the account and the database $TEST_DATABASE, so the hub could reach the database of production." >&2
    exit 1
fi

# Runs /hub migrate of the image that was loaded last, even when it does not serve yet.
migrate() {
    HUB_IMAGE=hub:next docker compose run --rm --no-deps -T hub migrate "$@" < /dev/null
}

case "${1:-}" in
    load)
        docker image rm hub:previous > /dev/null 2>&1 || true
        if docker image inspect hub:latest > /dev/null 2>&1; then docker tag hub:latest hub:previous; fi
        gunzip | docker load
        docker tag hub:latest hub:next
        # Until the database is ready, a restart has to bring back the image that is running now.
        if docker image inspect hub:previous > /dev/null 2>&1; then docker tag hub:previous hub:latest; fi
        migrate
        docker tag hub:next hub:latest
        ;;
    migrate)
        migrate "${@:2}"
        exit
        ;;
    rollback)
        docker tag hub:previous hub:latest
        ;;
    *)
        echo 'Usage: activate.sh load|migrate|rollback' >&2
        exit 1
        ;;
esac
docker compose up -d
