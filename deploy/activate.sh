#!/usr/bin/env bash
# Replaces the running hub.
# Usage: activate.sh configure < .env, activate.sh load < image.tar.gz, or activate.sh rollback
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
umask 077

TEST_DATABASE=hub_test
[[ -s database.env ]] || grep '^DATABASE_URL=' .env > database.env
if ! grep -qE "^DATABASE_URL=[^?]+/$TEST_DATABASE$" database.env; then
    echo "database.env does not name $TEST_DATABASE, so the hub could reach the database of production." >&2
    exit 1
fi

case "${1:-}" in
    configure)
        tr -d '\r' > .env.new
        if [[ -f .env ]] && ! cmp -s .env .env.new; then mv .env .env.previous; fi
        mv .env.new .env
        exit
        ;;
    load)
        docker image rm hub:previous > /dev/null 2>&1 || true
        if docker image inspect hub:latest > /dev/null 2>&1; then docker tag hub:latest hub:previous; fi
        gunzip | docker load
        ;;
    rollback)
        docker tag hub:previous hub:latest
        ;;
    *)
        echo 'Usage: activate.sh configure|load|rollback' >&2
        exit 1
        ;;
esac
docker compose up -d
