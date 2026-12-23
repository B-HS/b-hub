#!/usr/bin/env bash
# Copies the database of the hub for api.hyns.dev and points the .env next to this script to the copy.
# Usage: prepare-test.sh [MySQL container]
set -euo pipefail

CONTAINER=${1:-mysql}
TARGET=hub_test
ENV_FILE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/.env"
UNWANTED=(DISCORD_WEBHOOK_URL MONGODB_URI R2_END_POINT UPLOAD_SERVER_URL UPSTREAM_ORIGIN)

[[ -f $ENV_FILE ]] || { echo "$ENV_FILE 이 없습니다. 먼저 복사해 주세요."; exit 1; }
read -rsp 'MySQL root 비밀번호: ' MYSQL_PWD
echo
export MYSQL_PWD

inside() { docker exec -e MYSQL_PWD "$CONTAINER" "$@"; }
query() { inside mysql -uroot -N -e "$1"; }

mapfile -t sources < <(query "SELECT table_schema FROM information_schema.tables WHERE table_name = 'calendar_subscription' AND table_schema <> '$TARGET'")
[[ ${#sources[@]} -gt 0 ]] || { echo 'hub 의 DB 를 찾지 못했습니다. 비밀번호를 확인해 주세요.'; exit 1; }
SOURCE=${sources[0]}
if [[ ${#sources[@]} -gt 1 ]]; then
    echo "hub 의 DB 가 여러 개입니다: ${sources[*]}"
    read -rp '복사할 DB 이름: ' SOURCE
fi
[[ " ${sources[*]} " == *" $SOURCE "* ]] || { echo "$SOURCE 는 목록에 없습니다."; exit 1; }
if [[ -n $(query "SHOW DATABASES LIKE '$TARGET'") ]]; then
    echo "$TARGET 이 이미 있습니다. 다시 만들려면 먼저 삭제해 주세요."
    exit 1
fi

echo "$SOURCE 를 $TARGET 으로 복사합니다. $SOURCE 는 읽기만 합니다."
query "CREATE DATABASE $TARGET"
inside bash -c 'set -o pipefail; mysqldump -uroot --single-transaction --quick --no-tablespaces --set-gtid-purged=OFF "$1" | mysql -uroot --init-command="SET SESSION sql_log_bin = 0" "$2"' copy "$SOURCE" "$TARGET"

echo '외부 계정의 자격증명과 로그인 세션을 지웁니다.'
query "
    DELETE FROM $TARGET.session;
    DELETE FROM $TARGET.verification;
    DELETE FROM $TARGET.ai_providers;
    UPDATE $TARGET.account SET access_token = NULL, refresh_token = NULL, id_token = NULL, password = NULL;
    UPDATE $TARGET.mail_accounts SET credentials = NULL, is_active = FALSE;
    UPDATE $TARGET.spotify_accounts SET is_active = FALSE;
"

percent_encode() {
    local LC_ALL=C text=$1 index character code
    for ((index = 0; index < ${#text}; index++)); do
        character=${text:index:1}
        printf -v code '%d' "'$character"
        if [[ $character == [a-zA-Z0-9._~-] ]]; then printf '%s' "$character"; else printf '%%%02X' $((code & 255)); fi
    done
}
encoded=$(percent_encode "$MYSQL_PWD")
umask 077
rest=$(grep -v '^DATABASE_URL=' "$ENV_FILE" || true)
printf '%s\nDATABASE_URL=mysql://root:%s@%s:3306/%s\n' "$rest" "$encoded" "$CONTAINER" "$TARGET" > "$ENV_FILE"
chmod 600 "$ENV_FILE"

echo
for table in user posts calendar_event mail_messages cloud_assets; do
    echo "$table: 원본 $(query "SELECT COUNT(*) FROM $SOURCE.$table"), 복사본 $(query "SELECT COUNT(*) FROM $TARGET.$table")"
done
echo "메일 전문 검색 색인: $(query "SELECT IF(COUNT(*) > 0, '있음', '없음') FROM information_schema.statistics WHERE table_schema = '$SOURCE' AND index_name = 'ft_mail_messages_subject_body'")"
echo "root 의 인증 방식: $(query "SELECT GROUP_CONCAT(host, ' ', plugin SEPARATOR ', ') FROM mysql.user WHERE user = 'root'")"
for name in "${UNWANTED[@]}"; do
    if grep -qE "^$name=.+" "$ENV_FILE"; then echo "확인 필요: .env 의 $name 에 값이 있습니다. 시험 서버에서는 비워 두기로 한 항목입니다."; fi
done
echo '준비가 끝났습니다.'
