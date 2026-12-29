#!/usr/bin/env bash
# Copies the database of the hub for api.hyns.dev, creates an account that only reaches the copy and writes its address to database.env
# next to this script.
# Usage: prepare-test.sh [MySQL container]
set -euo pipefail

CONTAINER=${1:-mysql}
TARGET=hub_test
DATABASE_FILE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/database.env"

read -rsp 'MySQL root 비밀번호: ' MYSQL_PWD
echo
export MYSQL_PWD

query() { docker exec -e MYSQL_PWD "$CONTAINER" mysql -uroot -N -e "$1"; }
# The input of the command is not shown among the processes of the server.
inside_with_input() { docker exec -i -e MYSQL_PWD "$CONTAINER" "$@"; }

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
inside_with_input bash -s "$SOURCE" "$TARGET" << 'COPY'
set -o pipefail
mysqldump -uroot --single-transaction --quick --no-tablespaces --set-gtid-purged=OFF "$1" | mysql -uroot --init-command="SET SESSION sql_log_bin = 0" "$2"
COPY

echo '외부 계정의 자격증명과 로그인 세션을 지웁니다.'
query "
    DELETE FROM $TARGET.session;
    DELETE FROM $TARGET.verification;
    DELETE FROM $TARGET.ai_providers;
    UPDATE $TARGET.account SET access_token = NULL, refresh_token = NULL, id_token = NULL, password = NULL;
    UPDATE $TARGET.mail_accounts SET credentials = NULL, is_active = FALSE;
    UPDATE $TARGET.spotify_accounts SET is_active = FALSE;
"
# The tables of the apps are only there once the hub in production has them.
change_if_present() { if [[ -n $(query "SHOW TABLES FROM $TARGET LIKE '$1'") ]]; then query "$2"; fi; }
for table in site_session rbms_api_token rbms_ai_credential trip_ai_key trip_developer_api_token memo_webhook; do
    change_if_present "$table" "DELETE FROM $TARGET.$table"
done
for table in rbms_account iidx_account; do
    change_if_present "$table" "UPDATE $TARGET.$table SET password = NULL"
done

echo "$TARGET 만 쓰는 계정을 만듭니다."
password=$(openssl rand -hex 32)
# In a grant, _ stands for any character.
inside_with_input mysql -uroot << SQL
DROP USER IF EXISTS '$TARGET'@'%';
CREATE USER '$TARGET'@'%' IDENTIFIED BY '$password';
GRANT ALL ON \`${TARGET//_/\\_}\`.* TO '$TARGET'@'%';
SQL
umask 077
# The test server must not accept what is signed for production, whatever .env says.
printf 'DATABASE_URL=mysql://%s:%s@%s:3306/%s\nTRENDER_WEBHOOK_SECRET=\n' "$TARGET" "$password" "$CONTAINER" "$TARGET" > "$DATABASE_FILE"

echo
for table in user posts calendar_event mail_messages cloud_assets; do
    echo "$table: 원본 $(query "SELECT COUNT(*) FROM $SOURCE.$table"), 복사본 $(query "SELECT COUNT(*) FROM $TARGET.$table")"
done
echo "메일 전문 검색 색인: $(query "SELECT IF(COUNT(*) > 0, '있음', '없음') FROM information_schema.statistics WHERE table_schema = '$SOURCE' AND index_name = 'ft_mail_messages_subject_body'")"
echo '준비가 끝났습니다.'
