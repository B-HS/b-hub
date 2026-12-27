# 앱마다의 비교

`tools/compare` 는 원본과 새 hub 에 같은 요청을 보내 응답, 바뀐 행, 외부 요청을 견준다. 원본이 따로 있는 앱(`luck`, `lazy`, `iidx`, `trip`, `rbms`)은 `src/apps/<앱>` 의 설정으로 돌린다. hub 자신은 `src/apps/hub.ts` 이고 쓰는 법이 전과 같다.

2026-12-27 에 운영을 옮긴 뒤로 원본과 견주는 명령(`compare`, `routes`, `permissions`, `ownership`, `consumers`, `browser`)은 돌리지 않는다. 원본은 이 레포의 커밋 `cedf001` 이고 `ORIGIN_DIR` 로 알려 준다. 2026-12-28 에 옛 업로드 서버와 옛 정기 작업의 주소를 지우면서 `drive` 와 `logs` 묶음에서 그 항목을 뺐고, 뺀 뒤에는 돌려 보지 않았다. 새로 고친 것은 원본이 필요 없는 `bun run api` 와 `cargo test` 로 본다.

## 명령

`tools/compare` 에서 실행한다.

| 명령 | 하는 일 |
| --- | --- |
| `bun run compare --app=trip --self` | 원본끼리 견준다. 새 항목을 넣으면 먼저 이것이 0건인지 본다 |
| `bun run compare --app=trip [묶음...]` | 원본과 새 hub 를 견준다 |
| `bun run golden [앱] [이름...]` | 원본의 순수 함수를 불러 입력과 결과를 `golden/<앱>/<이름>.json` 에 쓴다 |
| `bun run golden --check` | 다시 계산해 저장된 파일과 같은지만 본다. 정의가 없는 파일이 있어도 실패한다 |

결과는 `.cache/report-<앱>.json`, 원본의 응답은 `.cache/origin-<앱>-<묶음>.json`, 서버의 오류는 `.cache/{origin,rust}.error.log` 에 남는다. 차이가 0건이어도 원본의 응답을 한 번 열어 본다. 양쪽이 똑같이 500 이어도 0건이다.

새 hub 와 견주려면 먼저 `cargo build` 를 하고, 앱의 `src/routes/<앱>/mod.rs` 에서 `IS_COMPLETE` 를 `true` 로 둔다. `false` 면 모든 답이 503 이다. 스위치(`domain_switch`)는 도구가 자료를 넣을 때 켠다. 앱의 표와 스위치가 있는 hub 에서만 돌아간다.

## 원본의 위치

기준 커밋은 `src/origins.ts` 에 있다. 도구가 그 커밋의 파일만 `.cache/origins` 에 풀고 의존성을 설치한다. 원본 폴더는 읽기만 하고, 그 옆의 `.env` 는 사본에 들어가지 않는다.

| 앱 | 변수 | 없을 때 |
| --- | --- | --- |
| luck, iidx, trip | `SITES_ORIGIN_DIR` | `ORIGIN_DIR` 옆의 `gumyo.net` |
| lazy | `LAZY_ORIGIN_DIR` | 꼭 적는다 |
| rbms | `RBMS_ORIGIN_DIR` | 꼭 적는다 |

Git 저장소가 아닌 폴더를 주면 있는 그대로 복사한다. 이때는 기준 커밋인지 확인하지 않는다.

## 원본을 띄우는 방법

- Next.js 앱은 `src/origin/next-server.ts` 가 `route.ts` 를 직접 부른다. 다섯 앱 모두 이 방법이나 Hono 의 `fetch` 로 뜬다. `'use cache'` 는 Bun 에서 아무 뜻이 없는 글자라서 저장 없이 매번 DB 를 읽는다. 그래서 `next start` 가 필요 없다.
- `next/headers`, `next/cache`, `next/server` 의 일부, `next-intl/server`, `server-only` 는 `src/origin/next-preload.ts` 가 대신한다. `getTranslations` 는 키를 그대로 준다.
- 주소의 매개변수는 퍼센트 문자를 풀어 넘긴다. Next.js 16.4.6 의 `next start` 와 주소 21개로 견줘 맞췄다.
- Server Action 은 비교 항목의 `action` 에 파일, 이름, 인자를 적고 `path` 와 `rust` 에 hub 의 주소와 방식을 적는다. 실패는 답에 든 `error.status` 와 코드로, 로그인 화면으로 보내는 것은 401 로 본다.
- 이 방법으로 볼 수 없는 것: `proxy.ts`, nginx 의 머리글, 끝의 빗금과 겹친 빗금의 308, Next.js 의 저장, 없는 주소의 HTML 화면, 형식을 적지 않은 글자 응답의 `content-type`.

## 앱을 더하거나 항목을 늘릴 때

| 파일 | 내용 |
| --- | --- |
| `src/apps/<앱>/app.ts` | 원본의 환경변수, 마이그레이션 폴더, 새 표의 이름과 모양(`tables`), 로그인(`signIn`), 정규화, id 의 모양 |
| `src/apps/<앱>/*seed*.sql` | 원본의 표에 넣을 자료(`database.seeds`)와 hub 의 표에 넣을 같은 자료(`hub.seeds`). 파일 여러 개를 이어 넣는다. 묶음에 `seeds` 를 적으면 그 묶음만 다른 자료로 시작한다 |
| `src/apps/<앱>/cases/*.ts` | 비교 항목 |
| `src/apps/<앱>/golden.ts` | 골든 파일을 뽑을 함수와 입력. 이 명령으로 만들 수 없는 파일은 이유와 함께 `src/golden/files.ts` 에 적는다 |

- **id.** `identifiers` 에 맞는 값은 나온 순서대로 번호를 매겨 견준다. 양쪽 시드에 모두 있거나 양쪽에 똑같이 보낸 값은 그대로 견준다. 서버가 새로 만드는 값의 모양이 늘면 여기에 더한다. 다른 값이 모두 같은 행이 여럿이면 DB 가 준 순서로 번호를 매기므로 헛차이가 날 수 있다. 한쪽이 id 를 하나 덜 만들면 그 뒤의 번호가 모두 밀리므로 첫 차이부터 고친다.
- **양쪽이 계산하는 값.** 곡, 코스, 파일의 해시처럼 입력에서 나오는 값은 `identifiers` 에 넣지 않는다. 번호로 바꾸면 틀린 값도 나온 순서만 같으면 같다고 나온다. rbms 의 모양은 `src/apps/rbms/identifiers.ts` 에 있다.
- **한도.** 요청마다 다른 방문자 주소를 보낸다. 한도를 볼 항목은 `headers` 에 같은 `x-forwarded-for` 를 적는다. 사용자마다 세는 한도는 우회하지 않는다.
- **머리글.** hub 가 모든 답에 붙이는 보안 머리글 여섯 개는 정해진 값이면 차이로 세지 않는다. 값은 `src/diff.ts` 의 `HUB_HEADERS` 에 있다. 다른 값이면 차이다. 원본의 기본 캐시 머리글이나 `no-store` 가 `private, no-store` 로 바뀐 것도 세지 않는다. 앱에만 해당하고, hub 자신의 비교에는 적용하지 않는다.
- **무작위 값.** `normalize` 는 id 에 번호를 매기기 전에 적용한다. 쿠키의 서명처럼 다시 쓰지 않는 값은 여기에 적는다. 그 조각이 id 의 모양과 우연히 같으면 뒤의 번호가 밀리기 때문이다.
- **시각.** `_at` 으로 끝나는 열의 밀리초는 숫자든 글자든 ISO 글자로 바꿔 견준다.
- **숫자.** `areNumberFormsCompared` 를 켠 앱(rbms)은 `5` 가 `5.0` 이 되면 알린다.
- **SQL 횟수.** 원본이 MySQL 인 trip 과 rbms 만 견준다.
- 원본이 Next.js 의 설정으로 붙이는 머리글은 `server.headers` 에 적는다.

### 답이나 동작이 다른 곳을 적는 방법

| 칸 | 쓰는 때 |
| --- | --- |
| `intended` | 답을 일부러 바꿨다. 상태만 본다. 모양은 Rust 의 시험이 지킨다 |
| `additions`, `omissions` | hub 에만 있거나 원본에만 있는 칸과 머리글 |
| `readHubAnswer` | 내용은 같고 둘러싼 봉투만 다르다. 정기 작업과 luck 이 쓴다 |
| `knownDifferences` | 값이 다른 이유가 있다. 양쪽의 값을 모두 적고, 다른 값이 나오면 차이로 센다 |
| `extraStatements` | SQL 이 더 많은 이유. 항목마다 적고, 앱 전체에 해당하면 `app.ts` 에 적는다(trip) |
| `ignoredTables` | 표의 모양이 달라 견줄 수 없다 |
| `unfinished`(묶음) | 답한 뒤에도 일이 이어진다. 표의 행이 이 모양이면 끝날 때까지 기다린다 |

앱의 스위치를 읽는 SQL 은 세지 않는다. 몇 초마다 다음 요청에 붙어 나오기 때문이다.

luck 은 공개 주소가 단일 앱에 남는다. 그래서 hub 가 주는 자료만 견주고, 숫자를 읽는 일과 캐시, 다른 사이트의 허용은 견주지 않는다.

## 다른 작업과 동시에 돌리기

포트와 컨테이너를 따로 쓴다. `COMPARE_SERVER_SLOT` 은 0~9 이고 서버의 포트를 1000씩 옮긴다. 프로젝트 이름이 겹치면 남의 컨테이너가 지워지므로 작업마다 다르게 짓는다. DB 를 지우고 만드는 명령은 프로젝트 이름으로, 읽는 접속은 포트로 간다. 그래서 `COMPARE_MYSQL_PORT` 만 바꾸고 이름을 적지 않으면 도구가 멈춘다.

```sh
export COMPOSE_FILE=compose.yml:tools/compare/compose.ports.yml COMPOSE_PROJECT_NAME=<작업마다 다른 이름>
export COMPARE_MYSQL_PORT=24106 COMPARE_REDIS_PORT=24179 COMPARE_SERVER_SLOT=5
export COMPARE_IMAP_PORT=24143 COMPARE_IMAP_RUST_PORT=24144
docker compose up -d --wait
```

앱의 비교는 MySQL 만 쓰고, 새 hub 와 견줄 때는 Redis 도 쓴다. hub 의 비교는 네 컨테이너를 모두 쓴다. `consumers` 와 `browser` 의 일부 포트는 고정돼 있어 동시에 돌릴 수 없다.

## 권한

앱의 주소는 `src/endpoints/<앱>.ts` 에 누가 쓸 수 있는지와 함께 적는다. 앱마다 방문자를 알아보는 방법이 달라 쿠키와 토큰, 계정, 관리자의 자료를 `src/endpoints/app-visitors.ts` 가 만든다.

| 명령 | 보는 것 |
| --- | --- |
| `bun run api` | 역할마다의 답, 다른 사이트의 쓰기, 공용 캐시, 남의 것. 새 hub 만 띄운다 |
| `bun run permissions` | 역할마다의 답을 원본과도 견준다. `--write-docs` 를 붙이면 `endpoint-permissions.md` 를 다시 쓴다 |

- `foreign` 은 관리자의 것을 일반 사용자가 요청하는 시험이다. 주소에 남의 것을 적을 수 없으면 `none` 이다.
- 경로에 적힌 본인만 쓰는 주소는 `access` 를 빈 목록으로 적는다.