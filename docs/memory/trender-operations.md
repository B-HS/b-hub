# trender 운영

작성: 2026-12-25. trender 의 테이블을 만들고, 기존 데이터를 옮기고, 수집기를 등록하고, 이전 사용자를 hub 계정에 연결하는 방법이다. hub 저장소만 보고 할 수 있게 필요한 SQL 을 모두 담았다. 설계의 이유와 API 전체는 `gumyo.net` 저장소의 `docs/memory/single-app/trender-hub-spec.md` 에 있다.

여기의 SQL 과 명령은 합성 데이터로만 실행했다. 운영 데이터, 시험 서버, 운영 서버에서는 아직 아무것도 하지 않았다. 원본의 행 수, 본문 크기, 정렬 규칙, 이전 사용자의 수는 모른다.

## 1. 순서

1. 시험 서버의 DB(`hub_test`)에 기준을 적고 코드를 배포한다. 테이블은 배포할 때 생긴다(2절, 3절).
2. `hub_test` 에서 데이터 이전을 처음부터 끝까지 해 보고 걸린 시간을 적는다(4절).
3. 수집기를 만들어 `hub_test` 로 끝까지 확인한다(5절).
4. Rust hub 가 운영을 맡고 예전 판으로 되돌릴 기간이 끝나면 운영에서 다시 한다. 데이터 이전, 수집기 연결, 화면 전환의 순서다. 빈 테이블은 Rust hub 를 운영에 올릴 때 이미 생긴다.
5. 이전 사용자를 연결한다(6절). 급하지 않다.

운영 DB 를 바꾸기 전에 백업하고 사용자 확인을 받는다. 예전 TypeScript 판에는 `/api/trender` 가 없다. hub 를 예전 판으로 되돌려야 하면 trender 화면부터 예전 앱으로 되돌리고 예전 수집을 켠다.

## 2. 테이블 만들기

`database/migrations` 의 `trender_create` 가 테이블 10개, FK 12개, 인덱스 12개를 만든다. 배포할 때 `/hub migrate` 가 적용하므로 따로 만들지 않는다. 표가 이미 있는 DB 에는 먼저 기준을 적는다. 방법과 실패했을 때 할 일은 `docs/memory/database.md` 에 있다.

서버의 bash 에서 아래 두 줄을 먼저 실행한다. 이 문서의 `hub_mysql` 은 모두 이 함수다. MySQL 컨테이너의 이름은 `deploy/prepare-test.sh` 의 기본값인 `mysql` 로 적었다.

```bash
read -rsp 'MySQL root 비밀번호: ' MYSQL_PWD && export MYSQL_PWD
hub_mysql() { docker exec -i -e MYSQL_PWD mysql mysql -uroot --default-character-set=utf8mb4 "$@"; }
```

- `user.id` 의 정렬 규칙이 DB 의 기본값과 다르면 FK 를 만들 수 없다. `/hub migrate --check` 가 알려 주고 아무것도 바꾸지 않는다. `ALTER DATABASE` 로 기본값을 `user.id` 의 규칙에 맞춘 뒤 다시 실행한다. 이미 있는 표는 바뀌지 않는다.
- 예전 TypeScript 판의 `db:push` 는 자기 `db/schema.ts` 에 없는 테이블을 지울 수 있다. 운영에 적용하기 전에 `db:push` 를 쓰지 않기로 하고 스크립트를 막는다.

배포한 뒤 `GET /api/trender/sources?lang=ko` 가 200 인지 직접 본다. 배포 뒤의 자동 확인은 이 테이블을 읽지 않는다.

## 3. 환경변수

| 이름 | 쓰는 곳 | 비웠을 때 |
| --- | --- | --- |
| `TRENDER_WEBHOOK_SECRET` | 수집 요청의 서명 확인. 수집기와 같은 값을 쓴다 | 서버는 시작하고 수집 요청 두 개만 503 이다 |

연결 도구는 새 변수를 쓰지 않는다. 실행 중인 컨테이너의 `DATABASE_URL` 을 읽는다.

- 값은 `openssl rand -hex 32` 로 만든다. 다른 비밀과 함께 쓰지 않고, 시험 서버와 운영 서버에 서로 다른 값을 넣는다. 같으면 한쪽에 보낸 요청이 다른 쪽에서도 통한다.
- 시험 서버의 `database.env` 에는 `TRENDER_WEBHOOK_SECRET=` 줄이 빈 값으로 있어야 한다. `deploy/prepare-test.sh` 가 적는다. 전에 만든 파일에는 없으므로 더한다. `.env` 보다 나중에 읽는 파일이라 이 값이 이긴다. 빈 값은 설정하지 않은 것과 같다.
- 시험 서버에서 수신을 시험할 때만 `database.env` 의 이 줄에 시험용 값을 넣고, 끝나면 다시 비운다. 바꾼 뒤에는 hub 폴더에서 `docker compose up -d` 를 실행해야 반영된다.
- `deploy/compose.yml` 의 `environment` 에는 빈 값으로도 적지 않는다. `database.env` 보다 우선한다.
- `deploy/prepare-test.sh` 는 `database.env` 를 새로 만들고 이 줄을 비운다. 시험용 값을 넣어 두었으면 다시 넣는다.
- 비밀을 바꿀 때는 수집기를 멈추고 양쪽을 함께 바꾼 뒤 다시 켠다.

## 4. 데이터 이전

원본은 trender 가 쓰던 MySQL 이고 읽기만 한다. 원본의 dump 를 hub 와 같은 MySQL 서버의 임시 DB `trender_import` 에 넣고, 거기서 hub 의 테이블로 복사한다. 기사와 리포트의 id 는 유지한다. 공유된 `/article/<id>` 와 `/report/<id>` 주소가 이 값을 쓴다.

옮기지 않는 것: 로그인 세션, 기사의 한국어 번역 본문, 수집 잠금과 통계. 필요하면 원본 dump 에서 찾는다.

### 다시 실행하거나 끊겼을 때

- 3~5단계의 INSERT 는 두 번 실행하면 중복 키 오류로 멈추고 한 행도 바뀌지 않는다. 끊겼으면 실패한 문장부터 이어서 한다. 3단계의 SQL 을 처음부터 다시 실행하면 `providers` 가 이미 있다는 오류에서 멈춘다.
- 4단계의 시간 보정 UPDATE 와 6단계는 여러 번 실행해도 결과가 같다. id 를 지정해 9시간을 빼는 보정은 실행할 때마다 더 빼므로 한 번만 한다.
- 시험용 DB 에서 처음부터 다시 할 때는 아래를 실행하고 2단계부터 한다. 나머지 여섯 테이블은 함께 비워진다. **새 화면을 연 운영 DB 에는 쓰지 않는다.** 새로 쌓인 기록이 모두 사라진다.
- 운영을 시작하기 전에 시험 때 만든 `trender_import` 를 지운다.

```sql
DELETE FROM trender_legacy_users;
DELETE FROM trender_reports;
DELETE FROM trender_articles;
DELETE FROM trender_sources;
DROP DATABASE trender_import;
```

### 시간대

| 원본 컬럼 | 저장된 값 | 옮길 때 |
| --- | --- | --- |
| `articles.published_at` (DATETIME) | UTC | 그대로. 일부 행만 9시간을 뺀다 |
| `articles.fetched_at`, `reports.created_at` (TIMESTAMP) | 정확한 순간 | 그대로 |
| `sources.last_used_at` (DATETIME) | 한국 시각 | 9시간을 뺀다 |
| `reports.period_start`, `period_end` (DATE) | 날짜 | 그대로 |

- hub 쪽의 SQL 은 모두 `SET time_zone = '+00:00'` 을 실행한 접속에서 돌린다. 다른 시간대에서 돌리면 `sort_at` 이 틀어진다. `docker exec -it -e MYSQL_PWD mysql mysql -uroot --default-character-set=utf8mb4 hub_test` 로 접속해 이어서 실행하면 된다. 접속을 새로 열면 이 문장부터 다시 실행한다.
- `mysqldump` 의 `--skip-tz-utc` 를 쓰지 않는다. 기본값이어야 TIMESTAMP 가 UTC 로 담긴다.
- 원본의 시간대가 한국이라는 것은 기록으로만 안다. 1단계에서 확인한다.

### 1단계. 원본 확인

원본 DB 에서 실행한다.

```sql
SELECT @@global.time_zone, @@session.time_zone, @@system_time_zone, TIMEDIFF(NOW(), UTC_TIMESTAMP());
SELECT TABLE_NAME, COLUMN_NAME, COLLATION_NAME FROM information_schema.COLUMNS
WHERE TABLE_SCHEMA = DATABASE() AND COLLATION_NAME IS NOT NULL;
SELECT vendor, COUNT(*) FROM sources GROUP BY vendor;
SELECT vendor, COUNT(*) FROM reports GROUP BY vendor;
SELECT COUNT(DISTINCT source_id) FROM articles;
SELECT MAX(LENGTH(content_original)), SUM(LENGTH(content_original) > 1048576) FROM articles;
SELECT id, url FROM articles WHERE url NOT REGEXP '^https?://';
SELECT COUNT(*) FROM articles WHERE published_at < '1000-01-01';
SELECT report_id, `rank`, COUNT(*) FROM report_items GROUP BY report_id, `rank` HAVING COUNT(*) > 1;
```

| 결과 | 기대 | 다르면 |
| --- | --- | --- |
| 시간 차이 | `09:00:00` | `last_used_at` 에서 뺄 시간을 맞춘다 |
| 기업 이름 | `openai`, `anthropic`, `google`, `naver`, `kakao`, NULL 뿐 | `src/trender/mod.rs` 의 `Vendor` 에 더할지, 옮기지 않을지 정한다. 모르는 값이 한 행이라도 있으면 그 행이 든 목록 전체가 500 이다 |
| 기사가 있는 소스 수 | 200 이하 | `sourceIds` 의 상한을 올린다 |
| 1MiB 를 넘는 본문 | 0 | 있어도 옮긴다. 많으면 수집 요청의 한도를 올린다 |
| `http` 가 아닌 주소 | 0 | 옮기지 않을 기사를 정해 2단계의 끝에서 뺀다. 화면이 이 주소를 링크로 쓴다 |
| 1000년보다 앞선 발행 시각 | 0 | 2단계의 끝에서 NULL 로 바꾼다. 그대로 옮기면 그 기사가 있는 목록을 끝까지 넘길 수 없다 |
| 번호가 겹치는 인용 | 0 | 그대로 진행한다. 5단계의 SQL 이 나중 것을 쓴다 |

### 2단계. 수집을 멈추고 복사

1. 새 수집기를 시험용 DB 로 끝까지 확인한 뒤에 원본의 매시간 수집을 끈다. 도는 중이면 끝날 때까지 기다린다. 끈 뒤 하루 안에 새 수집기를 켠다. 피드는 대개 최근 10~50개만 보여 주므로 늦으면 빠지는 기사가 생긴다.
2. 원본에서 아래 값을 적어 둔다. 7단계와 8단계에서 비교한다.
3. dump 를 만들고 임시 DB 에 넣는다. 사용자 기록은 나중에 따로 지울 수 있게 다른 파일로 받는다. 이전 사용자의 이름이 들어 있으므로 저장소와 공개된 곳에 두지 않는다.

```sql
SELECT MAX(id) FROM articles;
SELECT COUNT(*), MIN(UNIX_TIMESTAMP(fetched_at)), MAX(UNIX_TIMESTAMP(fetched_at)), SUM(UNIX_TIMESTAMP(fetched_at)) FROM articles;
SELECT COUNT(*), MIN(UNIX_TIMESTAMP(created_at)), MAX(UNIX_TIMESTAMP(created_at)), SUM(UNIX_TIMESTAMP(created_at)) FROM reports;
```

원본에 접속할 수 있는 곳에서 dump 를 만든다.

```bash
umask 077
mysqldump --single-transaction --quick --no-tablespaces --set-gtid-purged=OFF <원본 DB> \
    sources articles keywords_extracted reports report_items > trender.sql
mysqldump --single-transaction --quick --no-tablespaces --set-gtid-purged=OFF <원본 DB> \
    users favorites article_views > trender-users.sql
```

파일을 hub 서버로 옮기고 임시 DB 에 넣는다. `hub_mysql` 은 2절의 함수다.

```bash
hub_mysql -e 'CREATE DATABASE trender_import CHARACTER SET utf8mb4'
hub_mysql trender_import < trender.sql
hub_mysql trender_import < trender-users.sql
```

옮기지 않기로 한 기사가 있을 때만 임시 DB 에서 지운다. 인용이 그 기사를 가리키면 기사가 지워지지 않으므로 인용을 먼저 지운다.

```sql
DELETE FROM trender_import.report_items WHERE article_id IN (<기사 id>, ...);
DELETE FROM trender_import.articles WHERE id IN (<기사 id>, ...);
```

1000년보다 앞선 발행 시각이 있으면 이것도 임시 DB 에서 바꾼다.

```sql
UPDATE trender_import.articles SET published_at = NULL WHERE published_at < '1000-01-01';
```

이 두 가지는 dump 를 다시 넣을 때마다 한 번 더 한다.

### 3단계. 소스

여기부터는 hub 의 DB 를 고른 접속에서 실행한다. 두 DB 의 정렬 규칙이 다를 수 있어 문자열을 비교하는 곳마다 규칙을 적었다. 수집 대상 20개의 등록도 이 단계에서 끝난다.

```sql
SET time_zone = '+00:00';

CREATE TABLE trender_import.providers (
    provider_key varchar(64) NOT NULL PRIMARY KEY,
    kind varchar(20) NOT NULL,
    value varchar(512) NOT NULL,
    vendor varchar(20)
);

INSERT INTO trender_import.providers (provider_key, kind, value, vendor) VALUES
    ('zenn-ai', 'keyword', 'zenn:topic:ai', NULL),
    ('zenn-llm', 'keyword', 'zenn:topic:llm', NULL),
    ('qiita-ai', 'keyword', 'qiita:tag:ai', NULL),
    ('qiita-llm', 'keyword', 'qiita:tag:llm', NULL),
    ('geeknews', 'web', 'https://news.hada.io/rss/news', NULL),
    ('aitimes', 'web', 'https://www.aitimes.com/rss/allArticle.xml', NULL),
    ('yozm', 'web', 'https://yozm.wishket.com/magazine/feed/', NULL),
    ('naver-d2', 'web', 'https://d2.naver.com/d2.atom', 'naver'),
    ('kakaotech', 'web', 'https://tech.kakao.com/feed', 'kakao'),
    ('itmedia', 'web', 'https://rss.itmedia.co.jp/rss/2.0/aiplus.xml', NULL),
    ('publickey', 'web', 'https://www.publickey1.jp/atom.xml', NULL),
    ('hatena-it', 'web', 'https://b.hatena.ne.jp/hotentry/it.rss', NULL),
    ('openai', 'web', 'https://openai.com/news/rss.xml', 'openai'),
    ('anthropic', 'web', 'https://raw.githubusercontent.com/tim-hilde/anthropic-rss/main/docs/rss.xml', 'anthropic'),
    ('huggingface', 'web', 'https://huggingface.co/blog/feed.xml', NULL),
    ('deepmind', 'web', 'https://deepmind.google/blog/rss.xml', 'google'),
    ('google-research', 'web', 'https://research.google/blog/rss/', 'google'),
    ('simon-willison', 'web', 'https://simonwillison.net/atom/everything/', NULL),
    ('raschka', 'web', 'https://magazine.sebastianraschka.com/feed', NULL),
    ('marktechpost', 'web', 'https://www.marktechpost.com/feed/', NULL);

INSERT INTO trender_sources (id, provider_key, value, vendor, last_received_at)
SELECT s.id, p.provider_key, s.value, s.vendor, s.last_used_at - INTERVAL 9 HOUR
FROM trender_import.sources AS s
LEFT JOIN trender_import.providers AS p
    ON p.kind = CONVERT(s.kind USING utf8mb4) COLLATE utf8mb4_0900_ai_ci
    AND p.value = CONVERT(s.value USING utf8mb4) COLLATE utf8mb4_0900_ai_ci
WHERE p.provider_key IS NOT NULL
   OR EXISTS (SELECT 1 FROM trender_import.articles AS a WHERE a.source_id = s.id);

INSERT INTO trender_sources (provider_key, value, vendor)
SELECT p.provider_key, p.value, p.vendor
FROM trender_import.providers AS p
WHERE NOT EXISTS (
    SELECT 1 FROM trender_sources AS s
    WHERE s.provider_key = p.provider_key COLLATE utf8mb4_0900_ai_ci
);
```

- 기사도 없고 수집 대상도 아닌 소스는 옮기지 않는다.
- 마지막 문장이 넣은 행이 있으면 이름과 주소를 확인한다. 한 번도 수집하지 못한 대상이면 정상이다. 원본의 주소가 달라 짝이 맞지 않은 것이면 새로 넣은 행을 먼저 지우고, 원본 소스의 행에 그 `provider_key` 와 `vendor` 를 붙이고, `trender_import.providers` 의 `value` 를 원본의 주소로 고친다. 지우지 않으면 유일 키 오류가 난다. 4단계가 `provider_key` 로 행을 고르므로 그 전에 끝낸다.

### 4단계. 기사와 키워드

기사는 id 10,000개씩 나누어 넣는다. 첫 문장의 `?` 두 개를 `0` 과 `10000`, `10000` 과 `20000` 처럼 바꾸며 원본의 `MAX(id)` 까지 되풀이한다.

```sql
INSERT INTO trender_articles
    (id, source_id, url, lang, title_original, title_translated_ko, content_original, published_at, fetched_at, sort_at)
SELECT id, source_id, url, lang, title_original, title_translated_ko, content_original, published_at, fetched_at,
       COALESCE(published_at, fetched_at)
FROM trender_import.articles
WHERE id > ? AND id <= ?;

INSERT INTO trender_article_keywords (id, article_id, keyword)
SELECT MIN(id), article_id, ANY_VALUE(keyword)
FROM trender_import.keywords_extracted
GROUP BY article_id, CAST(keyword AS BINARY);
```

`aitimes` 와 `naver-d2` 에는 발행 시각이 9시간 늦게 저장된 기사가 남아 있을 수 있다. 기사는 발행하기 전에 수집할 수 없으므로 수집 시각보다 늦은 발행 시각을 찾아 고친다.

```sql
SELECT s.provider_key, s.value, COUNT(*), MAX(TIMESTAMPDIFF(MINUTE, a.fetched_at, a.published_at)) AS max_minutes
FROM trender_articles AS a
JOIN trender_sources AS s ON s.id = a.source_id
WHERE a.published_at > a.fetched_at + INTERVAL 10 MINUTE
GROUP BY s.id, s.provider_key, s.value;

UPDATE trender_articles AS a
JOIN trender_sources AS s ON s.id = a.source_id
SET a.published_at = a.published_at - INTERVAL 9 HOUR,
    a.sort_at = a.sort_at - INTERVAL 9 HOUR
WHERE s.provider_key IN ('aitimes', 'naver-d2')
  AND a.published_at > a.fetched_at + INTERVAL 10 MINUTE
  AND a.published_at <= a.fetched_at + INTERVAL 550 MINUTE;
```

- 첫 조회에 다른 소스가 나오거나 `max_minutes` 가 550을 넘으면 그 행은 고치지 말고 원인을 먼저 본다. UPDATE 도 550분까지만 고친다.
- 발행하고 8시간 50분이 지난 뒤에 수집한 행은 이 방법으로 찾을 수 없다. 아래 조회로 행을 뽑아 원문의 발행 시각과 몇 건 비교하고, 9시간 늦은 행이 있으면 id 를 지정해 `published_at` 과 `sort_at` 에서 9시간을 뺀다.

```sql
SELECT a.id, s.provider_key, a.url, a.published_at, a.fetched_at
FROM trender_articles AS a
JOIN trender_sources AS s ON s.id = a.source_id
WHERE s.provider_key IN ('aitimes', 'naver-d2')
  AND a.fetched_at >= '2026-06-22' AND a.fetched_at < '2026-07-03'
  AND a.published_at <= a.fetched_at + INTERVAL 10 MINUTE
ORDER BY s.provider_key, a.published_at;
```

### 5단계. 리포트

```sql
INSERT INTO trender_reports (id, kind, lang, vendor, period_start, period_end, title, markdown, created_at)
SELECT id, kind, lang, vendor, period_start, period_end, title, markdown, created_at
FROM trender_import.reports;

INSERT INTO trender_report_items (report_id, citation_number, article_id)
SELECT i.report_id, i.`rank`, i.article_id
FROM trender_import.report_items AS i
JOIN (SELECT MAX(id) AS id FROM trender_import.report_items GROUP BY report_id, `rank`) AS latest ON latest.id = i.id;
```

### 6단계. 이전 사용자의 기록

북마크와 읽음 기록을 주인과 연결하지 않은 채로 넣는다. 이 단계만으로는 누구의 화면에도 나타나지 않는다.

```sql
SELECT COUNT(*) FROM trender_legacy_users WHERE user_id IS NOT NULL;

DELETE FROM trender_legacy_users;

INSERT INTO trender_legacy_users (id, name)
SELECT u.id, u.username
FROM trender_import.users AS u
WHERE EXISTS (SELECT 1 FROM trender_import.favorites AS f WHERE f.user_id = u.id)
   OR EXISTS (SELECT 1 FROM trender_import.article_views AS v WHERE v.user_id = u.id);

INSERT INTO trender_legacy_marks (legacy_user_id, kind, target_id)
SELECT f.user_id, 'article_bookmark', COALESCE(n.id, f.target_id)
FROM trender_import.favorites AS f
LEFT JOIN trender_import.articles AS a ON a.id = f.target_id
LEFT JOIN trender_articles AS n ON n.url = CONVERT(a.url USING utf8mb4) COLLATE utf8mb4_0900_bin
WHERE f.target_type = 'article';

INSERT INTO trender_legacy_marks (legacy_user_id, kind, target_id)
SELECT f.user_id, 'report_bookmark', f.target_id
FROM trender_import.favorites AS f
WHERE f.target_type = 'report';

INSERT INTO trender_legacy_marks (legacy_user_id, kind, target_id)
SELECT v.user_id, 'article_view', COALESCE(n.id, v.article_id)
FROM trender_import.article_views AS v
LEFT JOIN trender_import.articles AS a ON a.id = v.article_id
LEFT JOIN trender_articles AS n ON n.url = CONVERT(a.url USING utf8mb4) COLLATE utf8mb4_0900_bin;
```

- **첫 조회가 0일 때만 이어서 실행한다.** 0이 아니면 이미 연결한 사용자가 있는 것이다. 연결 도구로 모두 되돌린 뒤에 한다. 그대로 비우면 되돌릴 때 무엇을 지울지 알 수 없게 된다.
- 비우고 다시 넣으므로 여러 번 실행해도 된다. 기록이 없는 이전 사용자는 옮기지 않는다.
- 지워진 리포트를 가리키는 북마크도 넣는다. 연결할 때 건너뛰고 수를 알린다.

### 7단계. 검증

2단계에서 원본에서 적은 값과 먼저 비교한다. 임시 DB 와 hub 의 테이블끼리만 비교하면 dump 에서 시각이 밀렸을 때 양쪽이 똑같이 틀린 채 일치한다.

```sql
SELECT @@session.time_zone;
SELECT COUNT(*), MIN(UNIX_TIMESTAMP(fetched_at)), MAX(UNIX_TIMESTAMP(fetched_at)), SUM(UNIX_TIMESTAMP(fetched_at)) FROM trender_articles;
SELECT COUNT(*), MIN(UNIX_TIMESTAMP(created_at)), MAX(UNIX_TIMESTAMP(created_at)), SUM(UNIX_TIMESTAMP(created_at)) FROM trender_reports;
```

옮긴 행을 비교한다.

```sql
SELECT 'articles' AS name, (SELECT COUNT(*) FROM trender_import.articles) AS old_count, (SELECT COUNT(*) FROM trender_articles) AS new_count
UNION ALL
SELECT 'reports', (SELECT COUNT(*) FROM trender_import.reports), (SELECT COUNT(*) FROM trender_reports)
UNION ALL
SELECT 'report_items', (SELECT COUNT(DISTINCT report_id, `rank`) FROM trender_import.report_items), (SELECT COUNT(*) FROM trender_report_items)
UNION ALL
SELECT 'keywords', (SELECT COUNT(DISTINCT article_id, CAST(keyword AS BINARY)) FROM trender_import.keywords_extracted), (SELECT COUNT(*) FROM trender_article_keywords)
UNION ALL
SELECT 'providers', (SELECT COUNT(*) FROM trender_import.providers), (SELECT COUNT(*) FROM trender_sources WHERE provider_key IS NOT NULL);

SELECT SUM(o.fetched_at <> n.fetched_at) AS fetched_at,
       SUM(NOT (o.published_at <=> n.published_at)) AS published_at,
       SUM(CRC32(COALESCE(o.content_original, '')) <> CRC32(COALESCE(n.content_original, ''))) AS content,
       SUM(CRC32(o.title_original) <> CRC32(n.title_original)) AS title,
       SUM(CRC32(COALESCE(o.title_translated_ko, '')) <> CRC32(COALESCE(n.title_translated_ko, ''))) AS title_translated,
       SUM(CRC32(o.url) <> CRC32(n.url)) AS url
FROM trender_import.articles AS o
JOIN trender_articles AS n ON n.id = o.id;

SELECT COUNT(*) FROM trender_articles WHERE sort_at <> COALESCE(published_at, fetched_at);
SELECT COUNT(*) FROM trender_import.reports AS o JOIN trender_reports AS n ON n.id = o.id
WHERE o.created_at <> n.created_at OR CRC32(o.markdown) <> CRC32(n.markdown);

SELECT 'legacy_users' AS name,
       (SELECT COUNT(*) FROM trender_import.users AS u
        WHERE EXISTS (SELECT 1 FROM trender_import.favorites AS f WHERE f.user_id = u.id)
           OR EXISTS (SELECT 1 FROM trender_import.article_views AS v WHERE v.user_id = u.id)) AS old_count,
       (SELECT COUNT(*) FROM trender_legacy_users) AS new_count
UNION ALL
SELECT 'article_bookmark', (SELECT COUNT(*) FROM trender_import.favorites WHERE target_type = 'article'), (SELECT COUNT(*) FROM trender_legacy_marks WHERE kind = 'article_bookmark')
UNION ALL
SELECT 'report_bookmark', (SELECT COUNT(*) FROM trender_import.favorites WHERE target_type = 'report'), (SELECT COUNT(*) FROM trender_legacy_marks WHERE kind = 'report_bookmark')
UNION ALL
SELECT 'article_view', (SELECT COUNT(*) FROM trender_import.article_views), (SELECT COUNT(*) FROM trender_legacy_marks WHERE kind = 'article_view');

SELECT m.kind, COUNT(*) AS total, SUM(IF(m.kind = 'report_bookmark', r.id, a.id) IS NULL) AS missing_target
FROM trender_legacy_marks AS m
LEFT JOIN trender_articles AS a ON m.kind <> 'report_bookmark' AND a.id = m.target_id
LEFT JOIN trender_reports AS r ON m.kind = 'report_bookmark' AND r.id = m.target_id
GROUP BY m.kind;
```

| 확인할 것 | 기대 |
| --- | --- |
| 접속 시간대 | `+00:00` |
| 기사와 리포트의 개수와 시각 | 2단계에서 적어 둔 값과 같다. 소수 자리 표시는 다를 수 있다. 뺀 기사가 있으면 그 기사 없이 다시 구해 비교한다 |
| `old_count` 와 `new_count` | 모든 줄에서 같다 |
| 기사 비교 | `published_at` 만 4단계에서 고친 행 수와 같고 나머지는 0 |
| `sort_at` 불일치, 리포트 불일치 | 0 |
| `missing_target` | 없어진 대상을 가리키는 기록의 수다. 연결해도 화면에 나오지 않으므로 사용자에게 알린다 |

SQL 이 끝나면 지금 trender 화면과 새 API 의 결과를 비교한다.

- 언어별 기사 첫 100개와 기업별 첫 40개의 순서. 4단계에서 고친 기사만 다를 수 있다.
- 소스 선택지, 기간 세 가지, 검색어 하나, 소스 하나를 고른 첫 페이지.
- 홈의 기업별 기사 수와 마지막 수집 시각.
- 주기와 언어마다 리포트 첫 60개. 만든 시각이 같은 것끼리는 순서가 다를 수 있다. 리포트 3개의 인용 링크가 같은 기사로 가는지도 본다.
- 같은 기사의 발행 시각이 두 화면에서 같은 한국 시각으로 나오는지.

확인이 끝나면 수집기를 연결하기 전에 기사 번호를 띄운다. 되돌린 뒤 예전 수집이 다시 돌아도 두 DB 가 같은 번호를 다른 기사에 붙이지 않는다.

```sql
SELECT MAX(id) + 1000000 FROM trender_articles;
ALTER TABLE trender_articles AUTO_INCREMENT = <위에서 나온 값>;
```

### 8단계. 전환과 되돌리기

1. 수집기를 연결해 기사가 들어오는지 확인한다(5절).
2. 원본의 `MAX(id)` 와 `COUNT(*)` 가 2단계에서 적은 값과 같은지 본다. 다르면 예전 수집이 더 돈 것이므로 멈추고 원인을 본다.
3. 화면을 새 앱으로 바꾼다. 이전 사용자의 북마크와 읽음은 연결할 때까지 보이지 않는다.
4. 예전 앱으로 오는 요청이 끊기면 사용자 기록만 다시 dump 해 임시 DB 에 덮어쓰고, 6단계와 7단계의 이전 사용자 비교를 다시 실행한다. 그동안 예전 앱에서 누르거나 해제한 것이 이때 반영된다.
5. 이전 사용자를 연결한다(6절).
6. 안정된 뒤 사용자 확인을 받고 `trender_import` 와 사용자 기록의 dump 를 지운다. 기사와 리포트의 dump 는 보관한다.

되돌릴 때는 화면을 예전 앱으로 바꾸고 예전 수집을 다시 켠다. 원본 DB 를 바꾸지 않았으므로 예전 화면은 그대로 동작한다. 그동안 hub 에만 쌓인 기사, 북마크, 읽음은 예전 화면에 없다.

다시 전환할 때는 hub 의 테이블을 비우지 않는다. 비우면 새 화면에서 만든 북마크와 읽음이 사라진다.

1. 예전 수집을 끄고 2단계의 dump 두 개를 새로 만들어 임시 DB 에 덮어쓴다. `CREATE DATABASE` 는 빼고 실행한다. `providers` 는 남는다.
2. 아래 SQL 로 원본에만 있는 기사를 더한다. 마지막 개수는 0 이어야 한다. 일부러 뺀 기사는 제외한다.
3. 위의 3번부터 다시 한다. 이미 연결한 이전 사용자가 있으면 6단계를 실행하기 전에 도구로 모두 되돌리고 나중에 다시 연결한다. 연결한 뒤 새 화면에서 해제했던 북마크는 이때 다시 나타난다.

```sql
SET time_zone = '+00:00';

INSERT INTO trender_articles
    (id, source_id, url, lang, title_original, title_translated_ko, content_original, published_at, fetched_at, sort_at)
SELECT a.id, t.id, a.url, a.lang, a.title_original, a.title_translated_ko, a.content_original, a.published_at, a.fetched_at,
       COALESCE(a.published_at, a.fetched_at)
FROM trender_import.articles AS a
JOIN trender_import.sources AS s ON s.id = a.source_id
JOIN trender_import.providers AS p
    ON p.kind = CONVERT(s.kind USING utf8mb4) COLLATE utf8mb4_0900_ai_ci
    AND p.value = CONVERT(s.value USING utf8mb4) COLLATE utf8mb4_0900_ai_ci
JOIN trender_sources AS t ON t.provider_key = p.provider_key COLLATE utf8mb4_0900_ai_ci
WHERE a.id > <처음 2단계에서 적은 MAX(id)>
  AND NOT EXISTS (
      SELECT 1 FROM trender_articles AS n
      WHERE n.url = CONVERT(a.url USING utf8mb4) COLLATE utf8mb4_0900_bin
  );

SELECT COUNT(*)
FROM trender_import.articles AS a
LEFT JOIN trender_articles AS n ON n.url = CONVERT(a.url USING utf8mb4) COLLATE utf8mb4_0900_bin
WHERE n.id IS NULL;
```

## 5. 수집

hub 는 스스로 수집하지 않는다. 밖의 프로그램이 `/api/trender/ingest` 로 글을 보낸다(사용자 결정 2026-12-28). 2026-12-27 부터 하루 동안은 정기 작업 `trender/collect` 가 한 시간마다 20곳을 읽었다. 그 코드는 2026-12-28 에 지웠고 커밋 `2f7099c` 의 `src/trender/collect` 에 있다. 서버의 crontab 에서 그 작업의 줄을 지우는 방법은 `jobs.md` 6절에 있다.

- 글이 들어오는 길은 [그림](./images/2026-12-28-trender-ingest-only.png)에 있다. 설명하려고 그린 것이고 화면 캡처가 아니다.
- 글은 처음 저장한 그대로 남는다. 같은 주소의 글을 다시 보내도 `skipped` 로 세고 바꾸지 않으므로 처음부터 본문을 함께 보낸다.
- 피드의 요약을 넣어 두고 나중에 전문으로 바꾸는 일도 저절로 되지 않는다. 아래 "본문이 빠진 기사 다시 받기" 의 명령으로만 채운다.
- 보내는 것이 멈춰도 알림은 오지 않는다. 아래 "수집이 끊겼는지 보기" 로 확인한다.

### 밖의 프로그램을 등록하는 순서

1. 비밀을 만들어 hub 와 수집기 저장소의 Actions secret 에 같은 값을 넣는다(3절). 시험용과 운영용을 나눈다.
2. 수집 대상이 `trender_sources` 에 있는지 본다. 4절 3단계를 마쳤으면 20개가 모두 있다.
3. 아래 "손으로 보내 보기" 로 서명을 확인한다.
4. 수집기를 켜고 `GET /api/trender/sources/status` 의 시각이 바뀌는지 본다.

수집 대상을 새로 더할 때는 행을 직접 넣는다. 등록하는 API 와 화면은 없다.

```sql
INSERT INTO trender_sources (provider_key, value, vendor) VALUES ('sample-blog', 'https://blog.example.test/rss.xml', NULL);
```

| 컬럼 | 넣을 값 |
| --- | --- |
| `provider_key` | 수집기가 `providerId` 로 보내는 이름. 64자까지이고 겹칠 수 없다. NULL 이면 기사를 받지 않는다 |
| `value` | 피드 주소나 `zenn:topic:ai` 같은 값. 화면이 여기서 표시 이름을 만든다 |
| `vendor` | 기업 소스면 `openai`, `anthropic`, `google`, `naver`, `kakao` 중 하나, 아니면 NULL. 다른 값을 넣으면 목록이 500 이 된다 |

피드 주소가 바뀌면 새 행을 만들지 않고 `value` 를 고친다. 기사가 있는 소스는 지워지지 않는다.

### 요청

| 주소 | 본문 | 한도 | 응답의 `data` |
| --- | --- | --- | --- |
| `POST /api/trender/ingest` | `{ "providerId", "items" }` | 항목 50개, 본문 5MiB | `{ "inserted", "skipped", "rejected": [{ "index", "field" }] }` |
| `POST /api/trender/ingest/check` | `{ "urls" }` | 주소 200개 | `{ "missing" }`. 아직 저장하지 않은 주소만 준다 |

두 요청 모두 헤더 세 개로 서명한다. 서명 대신 `all:trender:write` 권한이 있는 관리자의 API 토큰을 보내도 된다(`docs/memory/api-tokens.md`).

| 헤더 | 값 |
| --- | --- |
| `X-Trender-Timestamp` | 보내는 시각. UTC 밀리초 정수. 서버와 5분 넘게 차이 나면 거절한다 |
| `X-Trender-Content-SHA256` | 본문 바이트의 SHA-256. 소문자 16진수 |
| `X-Trender-Signature` | `HMAC-SHA256(비밀, 시각 + "." + 본문 해시)`. 소문자 16진수 |

수집기의 서명 코드가 맞는지는 아래 값으로 확인한다. 비밀 `test-secret`, 시각 `1798156800000`, 본문 `{"providerId":"openai","items":[]}` 일 때다.

- 본문 해시: `80bc87190a1a600d3c1cd0d909e2a074162cfcd901d6881a4fee9deb003a1887`
- 서명: `323c986e56c91ca8dd43d71d1426a178b109ff63d342dc8c466a4d7cf23edb40`

항목의 필드. 어기면 그 항목만 거절하고 나머지는 저장한다.

| 필드 | 규칙 |
| --- | --- |
| `url` | `http://` 나 `https://` 로 시작하고 제어 문자가 없는 768자 이하의 주소. 필수 |
| `titleOriginal` | 1자 이상. 512자를 넘으면 hub 가 자른다. 필수 |
| `lang` | `ko`, `ja`, `en`. 필수 |
| `publishedAt` | 시간대가 있는 RFC 3339. 지금보다 10분 넘게 앞서거나 1000년보다 앞서면 거절한다. 모르면 null |
| `contentOriginal` | UTF-8 로 1MiB 이하. 없으면 null |

### 수집기가 지킬 것

- 새 기사가 없어도 `items` 를 빈 배열로 보낸다. 피드를 읽지 못했으면 보내지 않는다. 그래야 글이 뜸한 소스와 멈춘 수집을 구분할 수 있다.
- 먼저 `/ingest/check` 로 새 주소를 고르고 그 글의 본문만 내려받는다.
- 발행한 지 14일이 넘은 글은 보내지 않고, 대상마다 한 번에 15개까지 보낸다.
- 시간대가 없는 날짜는 한국어는 서울, 일본어는 도쿄, 영어는 UTC 로 해석해 `Z` 나 `+09:00` 을 붙인다. 붙이지 않으면 거절한다.
- 문자열마다 `toWellFormed()` 를 부른다. 반으로 잘린 이모지가 하나라도 있으면 요청 전체가 400 이다.
- 본문을 가져오지 못했으면 피드의 요약으로 대신한다. 1MiB 를 넘으면 null 로 보낸다.
- 같은 실행이 겹치지 않게 한다(워크플로의 `concurrency`).
- 응답을 받지 못했으면 새 시각으로 다시 서명해 보낸다. 이미 저장된 기사는 `skipped` 로 세어진다.

### 손으로 보내 보기

API 토큰으로는 이렇게 보낸다. 토큰은 관리자가 `all:trender:write` 권한으로 발급한다. 첫 요청은 DB 를 바꾸지 않는다. 둘째 요청은 글을 저장하고, 저장한 글을 고치거나 지우는 API 는 없으므로 실제로 넣을 글로 한다.

```bash
read -rsp 'API 토큰: ' token
hub=https://api.gumyo.net
url='<글의 주소>'
curl -sS "$hub/api/trender/ingest/check" -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
    --data-binary "{\"urls\":[\"$url\"]}"
curl -sS "$hub/api/trender/ingest" -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
    --data-binary "{\"providerId\":\"geeknews\",\"items\":[{\"url\":\"$url\",\"titleOriginal\":\"<제목>\",\"lang\":\"ko\",\"publishedAt\":null,\"contentOriginal\":\"<p>본문</p>\"}]}"
```

처음 넣는 글이면 둘째 요청의 답은 `{"success":true,"data":{"inserted":1,"skipped":0,"rejected":[]}}` 다. 아래는 서명으로 보내는 방법이다.

`/ingest/check` 는 DB 를 바꾸지 않으므로 서명과 주소를 확인하는 데 쓴다. `openssl` 에 비밀을 인자로 넘기므로 자기 컴퓨터에서만 실행한다.

```bash
read -rsp 'TRENDER_WEBHOOK_SECRET: ' secret
hub=https://api.hyns.dev
body='{"urls":["https://example.com/post"]}'
timestamp="$(date +%s)000"
hash=$(printf %s "$body" | openssl dgst -sha256 -r | cut -d' ' -f1)
signature=$(printf %s "$timestamp.$hash" | openssl dgst -sha256 -hmac "$secret" -r | cut -d' ' -f1)
curl -sS "$hub/api/trender/ingest/check" -H 'Content-Type: application/json' \
    -H "X-Trender-Timestamp: $timestamp" -H "X-Trender-Content-SHA256: $hash" -H "X-Trender-Signature: $signature" \
    --data-binary "$body"
```

저장하지 않은 주소면 `{"success":true,"data":{"missing":["https://example.com/post"]}}` 가 온다.

### 실패 응답

| 상태와 코드 | 뜻 | 할 일 |
| --- | --- | --- |
| 503 `SERVICE_NOT_CONFIGURED` | hub 에 비밀이 없다 | 3절 |
| 401 `TRENDER_SIGNATURE_INVALID` | 헤더, 시각, 서명, 본문 해시 중 하나가 맞지 않는다. 이유는 나누어 알리지 않는다 | 비밀과 시계 확인 |
| 404 `TRENDER_PROVIDER_NOT_FOUND` | 등록하지 않은 `providerId` | 행을 넣는다 |
| 413 `TRENDER_BATCH_TOO_LARGE`, `PAYLOAD_TOO_LARGE` | 개수나 본문이 한도를 넘었다 | 나누어 보낸다 |
| 400 `VALIDATION_ERROR` | JSON 이 깨졌거나 `providerId`, `items`, `urls` 의 형식이 틀렸다 | 수집기 수정 |
| 500 `INTERNAL_ERROR` | DB 오류 | 새 시각으로 다시 서명해 보낸다 |

### 수집이 끊겼는지 보기

`GET /api/trender/sources/status` 는 `admin` 과 `operator` 로 로그인해야 열린다. `all:trender:read` 권한이 있는 토큰으로도 읽는다. 소스마다 마지막 수신 시각을 오래된 것부터 준다. 보내는 간격의 세 배가 넘으면 의심한다. 보내지 않았거나 보낸 항목이 모두 거절된 소스는 시각이 멈춘다.

거절한 항목은 `log_events` 에 `service` 가 `b-hub-trender`, `error_code` 가 `TRENDER_ITEMS_REJECTED` 인 경고로 남는다. 필드마다 거절한 개수만 있고 기사 내용은 없다.

공개 저장소는 60일 동안 활동이 없으면 GitHub 가 예약 실행을 끈다. 이때도 시각이 멈춘다.

### 본문이 빠진 기사 다시 받기

본문이 없거나 피드의 요약뿐인 채로 저장한 기사는 서버에서 이 명령으로 채운다. 서버를 멈추지 않는다. 사람이 부를 때만 돈다. 코드는 `src/trender/refill` 에 있고, 소스마다 본문을 찾는 방법은 `provider.rs` 의 표 하나다.

```bash
docker exec hub /hub trender-refill geeknews --check
docker exec hub /hub trender-refill geeknews
```

본문이 없거나 400자보다 짧은 기사를 최근 것부터 하나씩 연다. 화면의 본문이 저장한 것보다 길 때만 바꾼다. 원래 짧은 글은 그대로 둔다. 1초에 하나씩 열고, 열 번 연달아 읽지 못하면 멈춘다. 사람인지 확인하는 화면도 읽지 못한 것으로 센다. 그 화면을 우회하지 않는다(사용자 결정 2026-12-27). 다시 실행하면 아직 짧은 기사부터 이어서 한다.

본문을 피드로만 주던 8곳(`qiita-ai`, `qiita-llm`, `yozm`, `naver-d2`, `anthropic`, `simon-willison`, `raschka`, `marktechpost`)은 열 화면이 정해져 있지 않아 이 명령으로 채울 수 없다. 글의 주소는 다른 사이트가 정하므로 이 서버의 내부 망으로 가는 주소와 리다이렉트는 읽지 않는다.

## 6. 이전 사용자 연결

이전 사용자는 trender 가 자기 DB 를 쓰던 때의 사용자다. 북마크와 읽음 기록이 `trender_legacy_marks` 에 있고, 연결하기 전에는 어떤 화면과 API 에도 나오지 않는다. 4절 8단계의 4번까지 끝난 뒤에 연결한다.

서버에서 실행하고 질문에 답한다. 실행 중인 컨테이너의 환경변수를 그대로 쓰므로 DB 주소를 적지 않고, 서버를 멈추지 않는다.

```bash
docker exec -it hub /hub trender-link
```

`hub` 는 컨테이너 이름이다. 운영에서는 서버에 둔 명령으로 실행한다.

`-it` 를 빼면 목록만 보이고 끝난다. 첫 줄의 DB 이름이 의도한 DB 인지 먼저 본다.

### 연결하는 예시

이름과 메일은 모두 지어낸 것이다. 2번은 앞서 연결한 사람이다.

```text
DB: hub_test

이전 사용자 2명
1. sample-a: 기사 북마크 12, 리포트 북마크 3, 읽음 240, 대상 없음 1. 연결 안 됨
2. sample-b: 기사 북마크 1, 리포트 북마크 0, 읽음 8, 대상 없음 0. 연결: 홍길동 ho***@example.test (3f2a91c4)
번호를 입력하세요. 끝내려면 Enter: 1

sample-a 를 연결할 hub 계정의 이름이나 메일 일부. 돌아가려면 Enter: 홍길
1. 홍길동 ho***@example.test (3f2a91c4)
2. 홍길순 ho***@example.org (77b0e1d2)
번호를 입력하세요. 다시 찾으려면 Enter: 1

sample-a 의 기록을 홍길동 ho***@example.test (3f2a91c4) 에 연결합니다. 계속할까요? (y/N): y
연결했습니다.
기사 북마크: 더함 10, 이미 있음 2, 대상 없음 0
리포트 북마크: 더함 2, 이미 있음 0, 대상 없음 1
읽음: 더함 235, 이미 있음 5, 대상 없음 0
```

- 마지막 질문에 `y` 나 `Y` 로 답하기 전에는 아무것도 바꾸지 않는다. 그냥 Enter 를 누르면 한 단계 돌아가거나 끝난다.
- 계정은 이름이나 메일의 일부로 찾고 10명까지 보인다. 더 있으면 자세히 적으라고 알린다. 메일은 `@` 앞을 두 글자만 보이고, 끝의 괄호는 계정 id 의 앞 8자다.
- 더함은 계정에 새로 넣은 수, 이미 있음은 계정에 원래 있던 수, 대상 없음은 지워진 기사나 리포트를 가리켜 건너뛴 수다.
- 이전 이름이 여러 개인 사람은 같은 계정에 차례로 연결한다.
- 연결은 전부 되거나 하나도 되지 않는다. 다른 곳에서 먼저 연결했거나 계정이 없으면 이유를 알리고 바꾸지 않는다. 저장하는 중에 끊겼다는 오류가 나오면 목록에서 결과를 확인한다.

### 되돌리는 예시

이미 연결한 사람의 번호를 고르면 되돌릴지 묻는다. 위의 예시에서 이어진다.

```text
번호를 입력하세요. 끝내려면 Enter: 2

홍길동 ho***@example.test (3f2a91c4) 에 연결한 sample-a, sample-b 의 기록을 모두 되돌립니다. 계속할까요? (y/N): y
되돌렸습니다. 지운 수: 기사 북마크 11, 리포트 북마크 2, 읽음 243
```

- 같은 계정에 연결한 이전 사용자를 모두 함께 되돌린다. 한 사람만 되돌리면 두 사람이 함께 가진 북마크가 사라질 수 있다.
- 연결하면서 넣은 것만 지운다. 계정에 원래 있던 북마크와 읽음은 남는다.
- 연결한 뒤 화면에서 해제했다가 다시 누른 북마크는 되돌리면 지워진다. 시각을 저장하지 않아 구분할 수 없다.
- 다른 계정으로 바꾸려면 되돌린 뒤 다시 연결한다.
- hub 계정을 지우면 그 계정에 연결한 이전 사용자는 연결 안 됨으로 돌아간다.

### 끝낸 뒤

모두 연결하고 사용자가 화면에서 확인했으면, 확인을 받고 아래를 실행한다. 이전 이름과 기록은 개인정보라서 오래 두지 않는다. 연결한 북마크와 읽음은 그대로 남지만, 지운 뒤에는 되돌릴 수 없다. 도구에는 이 기능이 없다.

```sql
DELETE FROM trender_legacy_users;
```
