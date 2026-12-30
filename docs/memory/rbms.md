# rbms: 리듬 게임의 서버

작성: 2026-12-26. 배포된 게임과 그 웹 화면이 쓰는 서버다. 원본은 Next.js 의 route 이고 기준 커밋은 5404662 다. 앱을 두는 공통 규칙은 `apps.md` 에 있다. 여기에는 rbms 만의 규칙과, 여러 사람이 나눠 만들 때의 자리를 적는다.

## 1. 게임과의 약속

어기면 이미 배포된 게임이 로그인을 잃거나 기록을 버린다.

- **401 은 토큰이 확실히 없을 때만 준다.** 게임은 `GET /auth/me` 에서 401 을 한 번 받으면 토큰을 지운다. 오래된 버전은 403 에도 지운다. DB 오류, 접속 부족, 꺼진 앱은 모두 5xx 다.
- **서버의 잘못은 5xx 다.** 400, 403, 404, 409, 413, 422 를 받은 기록은 거절된 것으로 저장되고 저절로 다시 오지 않는다. 막을 때는 503 이다.
- 성공한 답에는 봉투가 없다. `/fe` 아래만 `{ success, data }` 로 감싼다.
- 정수에 소수점을 붙이지 않는다. 실수로 계산한 수를 내보낼 때는 `#[serde(serialize_with = "serialize_plain")]`(`src/rbms/number.rs`)을 붙인다.
- 시각은 정수 밀리초다. ISO 글자를 쓰지 않는다.
- 요청 한도를 원본보다 낮추지 않는다. 게임이 기록을 보내는 간격이 이 값에 맞춰져 있다.
- `/version` 의 `commit` 은 hub 의 커밋이 아니라 `RBMS_RULES_VERSION` 이다. 바뀌면 게임이 거절된 기록을 모두 다시 보낸다.
- 대전 입장권은 `contract/rbms/match/ticket.json` 과 글자까지 같다. 설정이 없으면 로그인보다 먼저 503 을 준다.

`contract/rbms` 는 게임 저장소의 `contract/` 를 그대로 복사한 것이다. 정본은 게임 쪽이다. 여기서 고치지 않는다.

## 2. 파일과 맡은 묶음

묶음마다 자기 파일만 고친다. 모듈과 라우터는 모두 연결돼 있어 `src/rbms/mod.rs` 와 `src/routes/rbms/mod.rs` 를 고치지 않아도 된다. 파일이 커지면 같은 이름의 폴더로 바꾼다.

| 묶음 | `src/rbms` | `src/routes/rbms` |
| --- | --- | --- |
| 뼈대 | `mod`, `config`, `error`, `extract`, `limits`, `number`, `origin`, `response`, `site`, `testing` | `mod`, `system` |
| S1 계정, 입장권 | `account/`, `player`, `ticket` | `account`, `link` |
| S2 곡, 점수, 리플레이 | `chart`, `score/`, `replay`, `rival`, `setting`, `build`, `room` | `play/` |
| S3 난이도표, 레이팅 | `table/`, `rating/` | `table` |
| S4 코스, 단위 | `course/`, `dan/` | `course` |
| S5, S6 순수 계산 | `analysis/`, `synthesis/` | 없음 |
| S7 AI 공통 | `ai/` 의 나머지 | `ai` |
| S11a 기록으로 만드는 AI 기능 | `ai/record/`, `ai/table_progress` | `ai_record` |
| S11b 판으로 만드는 AI 기능 | `ai/play/`, `ai/weakness_profile` | `ai_play` |
| S8 폴더 | `folder` | `folder` |
| S9 추적, 곡 패턴 | `trace/` | `trace` |
| S10 공개 조회, 대시보드 | `browse`, `dashboard` | `browse`, `dashboard` |
| S12 훈련곡 | `training` | `training` |

뼈대와 S1~S12 를 모두 만들었다. 난이도표와 실력 수치는 8절, 코스와 단위는 9절, AI 는 10절, 폴더는 11절, 추적과 곡 패턴은 12절, 공개 조회와 대시보드는 13절, AI 기능이 함께 쓰는 계산은 14절, 묶음을 이은 자리는 15절, 훈련곡은 16절, 기록으로 만드는 AI 기능은 17절, 판으로 만드는 AI 기능은 18절에 있다.

- 경로는 전체를 글자로 적는다. 비교 도구가 글자로 읽는다. 같은 자리의 매개변수는 이름이 같아야 서버가 시작한다: `{hash}`, `{playerId}`, `{courseHash}`, `{tableId}`, `{folderId}`, `{scoreId}`, `{id}`.
- 표의 이름에서 게임 계정의 id 는 `account_id` 이고 `user_id` 는 hub 사용자의 id 다. 섞으면 외래 키가 없는 표는 조용히 틀린다.

### 묶음이 서로 부르는 함수

모양을 먼저 정하고 묶음마다 나눠 만들었다. 지금은 모두 있다.

| 함수 | 만드는 묶음 | 쓰는 묶음 |
| --- | --- | --- |
| `Rbms::rank_points_of`, `rank_points`, `forget_rank_points` | S3 | S1, S2, S8, S10 |
| `Rbms::player_rating`, `rating_folders` | S3 | S10, S8 |
| `Rbms::displayed_dans` | S4 | S1, S2, S10 |
| `Rbms::tables`, `table`, `table_records`, `bundled_table`, `table_text`, `search_tables` | S3 | S2, S4, S8, S10, S11 |
| `Rbms::find_chart`, `chart_at`(경로의 해시), `is_blocked`, `refuse_blocked`, `ChartHashes::of` | S2 | S3, S9, S10, S12 |
| `Rbms::fill_chart_text`(빈 제목을 표에서 채운다) | S2 | S8, S10 |
| `Rbms::find_player`, `player`(없으면 404) | S2 | S4, S8, S10 |
| `score::play`(램프, 게이지, 배치, 판정 수), `score::value`(열에 맞는 수와 글자), `score::input` 의 쿼리 | S2 | S4, S9, S10 |
| `score::policy`(표지와 순위 대상), `Standing`, `check_time`, `check_build`, `build_trust`, `record_submission`, `record_refusal` | S2 | S4 |
| `Rbms::course_catalog` | S4 | S10 |
| `course::table::read_table`, `course::catalog::plan`, `store`, `dan::award_for_courses` | S4 | S3 |
| `Rbms::create_folder`, `add_to_folder`, `replace_folder`, `remove_folder`, `folder`, `folders`(11절) | S8 | S11, S12 |
| `Rbms::profile`, `PlayerProfile::new` | S1 | S2 |
| `rbms.ai.interpret`, `last_interpretation`, `credentials` | S7 | S11, S12 |
| `Rbms::level_summary`, `chart_tags`, `level_label` | S11a | S11b, S12 |
| `Rbms::weakness_profile`, `measure_weaknesses`, `profile_digest` | S11b | S11a, S12 |

`Tables` 와 `Ratings` 는 메모리에 두는 사본의 자리다. `Rbms` 의 필드로 이미 있다. 코스와 난이도표의 파일은 `assets/rbms` 에 있고 `table/mod.rs` 와 `course/definition.rs` 의 상수로 읽는다.

## 3. 핸들러를 쓰는 방법

- 핸들러는 `rbms::Result` 를 돌려준다. `RbmsError` 의 코드와 문구는 원본과 같고, 밖으로 나가는 `details` 는 `field`, `reason`, `provider`, `request_id`, `retry_after_seconds` 뿐이다. DB 오류는 번호만 기록한다. MySQL 의 문장에 보낸 값이 섞일 수 있기 때문이다.
- 본문은 `RbmsJson`, 쿼리는 `RbmsQuery`, 경로는 `RbmsPath` 로 읽는다. 틀린 칸의 이름은 원본처럼 `events.3.time_us` 로 나간다. **한도를 본문보다 먼저 세야 하면** `Request` 를 받아 `limits.count` 다음에 `read_json` 을 부른다.
- 본문의 상한은 `limits::body` 에 있다. 라우트에 `DefaultBodyLimit::max` 로 붙인다.
- 점수, 설정, 리플레이처럼 큰 본문은 `read_json` 대신 `rbms.room.receive(Kind::…, request)` 로 받는다. 5절의 메모리 규칙을 본다.
- 한도는 `Limit` 의 이름으로 센다. 로그인하지 않은 조회는 `count_visitor` 로 센다. 화면의 서버가 주소 없이 보낸 요청은 세지 않는다.
- 답은 따로 정하지 않으면 `private, no-store` 다. 공개 캐시를 허용할 주소만 머리글을 직접 붙인다.

| 추출기 | 받는 것 | 원본 |
| --- | --- | --- |
| `GameToken` | 게임의 토큰만 | `withApiToken` |
| `SiteAccount` | 웹 세션의 게임 계정. 없으면 401, hub 로 로그인했지만 게임 계정이 없으면 409 `GAME_ACCOUNT_REQUIRED` | `withSession` |
| `Player` | 토큰이 있으면 토큰만, 없으면 웹 세션 | `withBearerOrSession` |
| `AdminSession` | hub 로 로그인한 관리자 | `withAdmin` |
| `AdminToken` | hub 가 만든 API 토큰의 주인이 관리자일 때 | `withAdminBearer` |

게임의 토큰과 게임 비밀번호로 만든 웹 세션으로는 관리자가 될 수 없다. 연결된 hub 사용자가 관리자여도 같다.

쿠키로 하는 쓰기는 `Origin` 이 `RBMS_PUBLIC_URL` 과 정확히 같아야 한다. 토큰을 함께 보내도 같다. 라우터와 추출기가 확인하므로 핸들러에서 할 일이 없다. 쿠키 없이 토큰만 있거나, 쿠키와 `Origin` 이 모두 없는 요청은 게임이므로 보지 않는다. 쿠키가 없어도 화면에서만 와야 하는 주소(로그인, 가입)는 `require_own_page` 를 부른다. `RBMS_PUBLIC_URL` 이 비면 `src/site.rs` 의 주소를 쓴다.

## 4. 계정과 로그인

| 주소 | 하는 일 |
| --- | --- |
| `POST /auth/register`, `POST /auth/login` | 게임. 토큰을 준다. 쿠키는 주지 않는다 |
| `GET /auth/me`, `DELETE /auth/token/current` | 게임 |
| `POST /fe/auth/register`, `POST /fe/auth/login` | 웹. 게임 아이디와 비밀번호로 세션을 만든다 |
| `GET /auth/start`, `GET /auth/callback` | hub 의 GitHub 와 Google 로그인. 게임 계정이 없으면 `/connect` 로 보낸다 |
| `GET /auth/get-session`, `POST /auth/sign-out` | 웹의 두 가지 로그인이 함께 쓴다 |
| `GET /fe/account` | 지금 누구로 로그인했는지와 게임 계정. `hub` 의 `mark` 를 아래 네 주소에 `X-Hub-Viewer` 로 되돌려 보내면, 그사이 다른 사람이 로그인했을 때 409 `VIEWER_CHANGED` 로 막는다(`apps.md` 9절) |
| `POST /fe/account/link`, `POST /fe/account` | hub 사용자에게 게임 계정을 잇거나 새로 만든다 |
| `PUT /fe/account/password`, `DELETE /fe/account/link` | 하루 안에 hub 로 로그인했을 때만 된다. 아니면 403 `SESSION_NOT_FRESH` |

- 웹 세션은 두 가지이고 쿠키는 `__Host-rbms.session` 하나다. 게임 비밀번호로 만든 것과 hub 로 로그인한 것이 모두 공용 표 `site_session` 에 있다. 공통 규칙은 `apps.md` 9절, rbms 가 채우는 부분은 `src/rbms/site.rs` 다.
- 비밀번호로 새로 로그인하면 그 브라우저의 앞 세션이 끝난다.
- 이은 hub 사용자가 정지되면 웹의 비밀번호 로그인은 403 이고 이미 있던 비밀번호 세션은 없는 것으로 본다. 게임의 로그인과 토큰은 정지를 보지 않는다.
- 비밀번호 계산은 오래 걸린다. 확인한 뒤에 토큰이나 세션을 만들 때는 `Accounts::hold` 로 그 비밀번호가 아직 그대로인지 다시 본다. 비밀번호를 바꾸거나 비우는 쪽은 계정의 행을 먼저 고치고 나서 로그인을 끊는다. 이 순서를 지킨다.
- 잇는 증거는 게임 비밀번호 하나다. 토큰과 이메일은 근거가 아니다. 이메일은 아무도 확인하지 않았다.
- 비밀번호를 바꾸면 그 계정의 토큰과 웹 세션이 모두 끝난다. `revoke_others: false` 를 보내면 남는다.
- `guest` 는 대소문자와 관계없이 새 아이디로 쓸 수 없다. 원본의 규칙이다. 답은 400 `VALIDATION_ERROR` 이고 `details` 는 `{ "field": "id", "reason": "invalid_format" }` 다. 쓸 수 없는 글자가 있을 때와 같으므로, 화면은 글자를 먼저 확인하고 그래도 이 답이 오면 쓸 수 없는 이름이라고 알린다. 게임과 웹의 가입, `POST /fe/account` 가 같다.
- 아이디가 `[A-Za-z0-9_-]{1,64}` 가 아니면 DB 를 찾지 않고 해시만 한 번 계산한 뒤 401 이다. DB 의 비교는 악센트와 전각을 무시한다.
- 웹에서 틀린 비밀번호는 계정과 주소의 짝마다 한 시간에 20번, 계정 전체로 200번까지다(`details.reason` 이 `account_attempts`, 기다릴 시간은 `Retry-After`). 맞은 것은 세지 않는다. 게임의 로그인에는 걸지 않는다. 걸면 남이 게임을 막을 수 있다.
- 비밀번호 계산은 웹이 `Lane::Page`, 게임이 `Lane::Password` 를 쓴다. 웹의 요청이 몰려도 게임이 기다리지 않는다.

관리자가 연결을 바로잡는 명령이다. 두 계정의 이름을 보이고 확인을 받으므로 터미널에서 `docker exec -it` 로 실행한다.

```bash
/hub rbms-account link <게임 아이디> <hub 사용자 id>   # 아무에게도 연결되지 않은 계정을 잇는다. 비밀번호와 AI 키를 지우고 웹의 비밀번호 로그인을 끊는다. 게임의 토큰은 둔다
/hub rbms-account move <게임 아이디> <hub 사용자 id>   # 남에게 연결된 것을 옮긴다. 비밀번호와 AI 키를 지우고 모든 로그인을 끊는다
```

둘 다 새 비밀번호는 이어진 사용자가 웹에서 정한다. AI 키는 hub 사용자의 것이라 앞 사람의 키는 앞 사람에게 남고, 새 사용자는 자기 것을 쓴다. 옮기는 동안 확인 중이던 키는 저장하지 않고 401 을 준다. `/hub revoke-access` 는 이은 게임 계정의 비밀번호, 웹 로그인, 토큰도 함께 끝낸다. hub 사용자를 지우면 게임 계정은 남고 웹의 비밀번호 로그인만 끝난다.

## 5. 점수, 리플레이, 설정

- 점수를 받는 순서는 토큰, 한도, 본문, `check_score`, 곡 만들기, 저장, 최고 기록이다. `check_score` 의 순서가 어떤 오류가 먼저 나오는지를 정한다. 본문을 읽은 뒤의 거절은 `rbms_submission_audit` 에 남긴다. 서버의 잘못(500)과 너무 큰 본문은 남기지 않는다.
- **최고 기록은 `Rbms::improve_best` 만 쓴다.** `INSERT IGNORE` 를 먼저 하고, 있으면 "더 좋을 때만" 조건을 단 `UPDATE` 를 한다. 먼저 읽고 나서 쓰는 방법으로 바꾸면 동시에 온 두 판 가운데 나쁜 쪽이 남을 수 있다.
- 비교하는 순서는 램프, 보조 등급, EX, BP(적은 쪽)다. SQL 에서는 `(clear, assist_grade, ex_score, ?) > (?, ?, ?, minbp)` 처럼 BP 만 양쪽을 바꿔 적는다. Rust 에서는 `Standing` 이다. 둘을 함께 고친다.
- 일반과 자동 스크래치의 최고 기록은 따로 둔다. 함께 볼 때는 더 좋은 쪽 하나이고 같으면 일반이다.
- 같은 사람, 같은 곡, 끝난 시각이 같은 초인 점수는 같은 판이다. 저장된 판의 id 를 주고 최고 기록을 한 번 더 맞춘다. 표지와 `ranked` 는 이번 본문으로 계산한다.
- 설정은 쓰는 문장 하나가 이전 시각을 확인한다. 충돌의 답(409)은 오류 봉투가 아니라 `{ conflict, server }` 다.
- 리플레이의 사건은 다시 적은 JSON 글자로 저장한다. 읽고 쓰는 계산은 `heavy::run` 에서 한다.
- 순위, 라이벌, 추월은 저장해 두지 않고 매번 DB 에서 읽는다.
- 저장은 `Rbms::finish` 안에서 한다. 게임은 5초 뒤에 연결을 끊는다. 그래도 최고 기록과 감사 기록, 리플레이와 점수의 연결까지 끝낸다.
- 리플레이의 저장과 점수에 잇는 일은 한 트랜잭션이다. 점수의 행을 먼저 잠그므로 같은 점수의 리플레이가 동시에 와도 하나만 남는다.

메모리는 앱 다섯이 함께 쓴다. 한 사람이 큰 요청을 몰아 보내도 넘치지 않게 `src/rbms/room.rs` 가 한꺼번에 들고 있을 양을 정한다.

| 것 | 한꺼번에 | 자리를 돌려주는 때 |
| --- | --- | --- |
| 점수와 코스의 본문 | 4 MiB | 저장이 끝났을 때 |
| 설정의 본문 | 4 MiB | 답을 만들었을 때 |
| 리플레이의 본문 | 32 MiB | 저장이 끝났을 때 |
| `GET /replays/{id}` 의 답 | 4개 | 답을 다 보냈을 때 |

- 본문은 `Content-Length` 만큼 자리를 얻은 뒤에 읽는다. 3초 안에 자리가 없으면 503 과 `Retry-After` 다. 보통의 점수는 1 KiB 에서 2 KiB 라 기다리지 않는다.
- `extra` 는 `Value` 로 만들지 않는다. 값 하나가 수십 바이트라 본문의 40배까지 커진다. 저장할 것은 글자로 옮겨 적는 `Extra`, 확인만 할 것은 `Unstored` 로 받는다.
- 리플레이의 사건은 저장된 글자를 그대로 답에 이어 붙인다.

## 6. 원본과 일부러 다르게 한 것

| 것 | 이유 |
| --- | --- |
| 스키마 오류의 `reason` 이 영어 문장 대신 `too_long` 같은 이름 | 게임은 보여 주기만 한다 |
| 칸이 둘 이상 틀리면 `field` 가 원본과 다를 수 있다 | 원본은 스키마의 순서, 여기는 형식이 틀린 칸이 먼저다 |
| 429 와 503 에 `Retry-After` 추가 | 게임은 읽지 않는다 |
| 없는 주소와 틀린 메서드에도 오류 봉투 | 상태는 같다. 원본은 본문이 없다 |
| 로그인과 가입이 `application/json` 만 받는다 | 게임은 늘 이 형식으로 보낸다 |
| 웹 세션이 30일 대신 7일이고 쓰는 동안 늘어난다 | 다른 사이트와 같게 한다 |
| 토큰 없는 큰 본문은 413 대신 401 | 게임에서는 생기지 않는다 |
| 토큰 없는 점수는 늘 401. `guest` 를 받지 않는다 | 비회원의 제출을 뺐다. 저장된 비회원의 행은 남아 있다 |
| 같은 판이 동시에 두 번 오면 500 대신 중복 답 | 게임이 다시 보내지 않아도 된다 |
| `/admin/chart-blocklist` 에 게임의 토큰을 보내면 403 대신 401 | 스크립트는 hub 의 토큰을 쓴다 |
| 곡의 빈칸을 채울 때 바뀐 열만 쓴다 | 결과는 같다. 원본은 행 전체를 다시 썼다 |
| 다른 곡이 이미 쓰는 `md5` 가 든 점수는 그 `md5` 를 빼고 저장한다. 원본은 실패할 수 있었다 | 게임은 500 을 받은 점수를 계속 다시 보낸다 |
| 짝 없는 서로게이트, 같은 이름의 칸이 두 번 나오는 본문, UTF-8 이 아닌 바이트는 400 | Rust 로 만든 게임은 이런 본문을 만들 수 없다 |
| 쿼리의 수는 십진수와 지수만 받는다. `0x10` 은 400 | 게임과 화면은 십진수만 보낸다 |
| 큰 요청이 몰리면 503 과 `Retry-After` | 원본은 막지 않았다. 게임은 503 을 받은 기록을 다시 보낸다 |
| 같은 점수의 리플레이가 동시에 와도 하나만 저장 | 원본은 둘 다 저장하고 나중 것을 이었다 |
| 코스의 본문에 같은 이름이 두 번 있거나, `1e400` 처럼 너무 큰 수나 짝 없는 서로게이트가 있으면 201 대신 400 | JSON 을 읽는 도구가 다르다. 게임은 이렇게 보내지 않는다 |
| 코스 순위의 `limit=0x10`, `0b11`, `0o7` 은 200 대신 400 | 십진수만 읽는다. 게임은 십진수로 보낸다 |
| `/courses/%FF` 처럼 글자가 되지 않는 주소는 500 대신 404 | 그런 코스는 없다 |
| 공급자의 답에 짝이 없는 서로게이트(반쪽만 있는 이모지)가 있으면 U+FFFD 로 바꿔 읽는다 | 원본은 깨진 글자를 그대로 둔다. UTF-8 로는 담을 수 없다. 나머지 답과 토큰 수는 그대로 쓴다 |

## 7. 시험

`rbms::testing::GameServer` 가 앱을 켠 서버와 계정 셋(`src/rbms/seed.sql`)을 준비한다.

```rust
let server = GameServer::start("이름").await;
let answer = server.send(&Request::get("/auth/me").token(OWNER_TOKEN)).await;
let answer = server.send(&Request::post("/fe/tokens").session("hub-owner").on_page().json(body)).await;
```

`hub-owner`, `hub-owner-stale`(로그인한 지 이틀), `hub-admin`, `hub-other`(게임 계정이 없다)는 hub 로 로그인한 세션의 쿠키이고, 같은 글자가 hub 의 API 토큰이기도 하다. 게임 비밀번호로 만든 세션은 `server.sign_in("rbms-user-owner")` 로 얻는다.

원본의 함수에서 뽑은 결과는 `tools/compare/golden/rbms` 에 있다. 정의는 `tools/compare/src/apps/rbms` 의 `*-golden.ts` 이고 `golden.ts` 가 모두 잇는다. `tools/compare` 에서 `bun run golden rbms` 로 다시 뽑는다.

점수, 리플레이, 설정, 라이벌, 관리 주소를 원본과 나란히 견주는 항목은 `cases/play.ts` 다. 시드는 `play-seed.sql`(원본)과 `play-hub-seed.sql`(hub), 표의 이름은 `play-tables.ts` 에 있다. 게임이 보내는 파일은 `src/routes/rbms/play/tests.rs` 가 원본의 답과 함께 확인한다.

원본 서버와 나란히 견줄 때 쓰는 코스와 단위의 자료는 `tools/compare/src/apps/rbms/course-seed.sql`(원본)과 `course-hub-seed.sql`(hub)이고 항목은 `cases/courses.ts` 다. 사람은 `play-seed.sql` 의 것을 쓴다.

## 8. 난이도표와 실력 수치

### 표의 종류

| 표 | 자료 | 바뀌는 때 |
| --- | --- | --- |
| `insane1` | `assets/rbms/tables/insane1` | 배포할 때. 해시는 `source.json` 에 있고 시험이 확인한다 |
| `stella-st`, `stella-sl` | `rbms_table_snapshot`. 받은 바이트를 gzip 으로 보관한다 | 매일의 갱신 |
| `blocked` | `rbms_chart_blocklist` 로 만든다. 비면 표가 없다 | 관리자가 곡을 더할 때 |
| 등록한 표 | `rbms_difficulty_table` 과 폴더, 곡, 코스 | `POST /tables` |

위의 셋과 등록한 표는 서로 다른 기능이다. `Rbms::tables` 는 등록한 표를 주지 않는다.

| 주소 | 답 |
| --- | --- |
| `GET /fe/tables`, `/fe/tables/{tableId}` | 화면. 봉투가 있고 공개 캐시를 허용한다 |
| `GET /fe/tables/{tableId}/records` | 로그인한 사람의 최고 기록. 일반 판과 자동 스크래치 판 가운데 나은 것 하나이고 같으면 일반 판이다 |
| `GET /tables/{tableId}/header.json`, `data.json` | 게임과 다른 프로그램. 원본에서는 `/api` 밖에 있어 앞단이 넘겨야 한다 |
| `GET /tables`, `/tables/{tableId}` | 등록한 표. 봉투가 없다 |
| `POST /tables` | hub 로 로그인한 관리자가 표를 통째로 바꾼다 |

- **`data.json` 의 바이트를 바꾸지 않는다.** 받은 표는 받은 그대로(앞의 BOM 만 뗀다), 묶인 표는 파일을 한 줄로 다시 쓴 것이다. `ETag` 는 답이 아니라 파일의 SHA-256 앞 32자다.
- `data_url` 의 주소는 `RBMS_PUBLIC_URL` 로만 만든다.
- 요청마다 사본의 해시와 시각만 읽고, 달라졌을 때만 다시 푼다. 사본을 읽지 못하면 그 표만 빠지고 한 번 기록한다.
- 등록한 표의 저장은 표, 폴더, 코스의 세 단계가 따로 커밋된다. 같은 곡이 한 폴더에 두 번 있으면 500 이고 표의 이름은 이미 바뀐 뒤다. 목록에서 두 표가 함께 가진 코스는 양쪽에 두 번씩 나온다. 둘 다 원본과 같다.
- `blocked` 의 곡 순서는 `icu_collator` 로 정한다. 원본의 `localeCompare` 는 수를 수로, 일본어와 기호를 유니코드의 순서로 견주는데 표준 라이브러리에는 없다.

### 매일의 갱신

`Rbms::refresh_tables(RefreshOptions)` 가 두 표를 차례로 받는다. `is_preview` 는 아무것도 쓰지 않고 같은 모양으로 답한다. 표 하나가 실패해도 다음 표로 넘어가고, 실패한 표는 전의 사본을 그대로 쓴다.

| `outcome` | `reason` |
| --- | --- |
| `failed` | `fetch_failed`(접속, 20초, 리다이렉트), `http_status`, `too_large`(머리 1MiB, 곡 8MiB), `unexpected_error` |
| `rejected` | `not_json`, `header_invalid`, `name_mismatch`, `symbol_mismatch`, `data_url_off_site`, `entries_invalid`, `duplicate_md5`, `too_few_entries`(처음에는 500곡부터), `shrank`(10% 넘게 줄었다), `changed_too_much`(25% 넘게 바뀌었다) |
| `saved`, `unchanged` | 없음. 코스를 등록하지 못했으면 `course_sync_failed` |

- 마지막 결과는 `rbms_table_snapshot.last_outcome` 에 `rejected:shrank` 처럼 남는다.
- 계산 자리가 차 있으면 자리마다 여덟 번(약 24초)까지 다시 기다린다. 그래도 없으면 `failed:unexpected_error` 로 남는다. 이 시험은 다른 시험의 자리를 막아서 따로 돌린다: `cargo test --lib -- --ignored --exact rbms::table::refresh::tests::copies_a_table_although_others_are_busy`. DB 오류로 멈춘 때는 원본처럼 남기지 않는다.
- `allows_large_changes` 는 마지막 두 거절만 넘긴다. 사람이 표를 본 뒤에 쓴다.
- 코스와 단위까지 이은 방법, 정기 작업, 크게 바뀐 표를 받아들이는 명령은 15절에 있다.

### 실력 수치

- 저장하지 않고 읽을 때마다 계산한다. 공식은 `src/rbms/rating/formula.rs` 다. 반올림하는 횟수와 순서까지 원본과 같아야 소수 둘째 자리가 맞는다.
- 모두의 수치(`rank_points`)만 60초 두고 함께 온 요청은 한 번만 계산한다. 점수를 저장한 쪽은 커밋한 뒤에 `forget_rank_points` 를 부른다. 순위에 드는 판이면 최고 기록이 아니어도 부른다. 램프가 낮아도 점수가 높으면 수치가 바뀌기 때문이다. 그때 이미 돌고 있던 계산의 결과는 그 뒤에 묻는 사람에게 주지 않는다. 한 사람의 수치는 늘 새로 계산한다. 순위표는 이 수치를 받아 따로 60초 둔다(13절).
- **`rating_folders` 의 답을 저장하지 않는다.** 게임이 목록의 시각과 내용을 따로 읽어, 어긋나면 옛 내용을 계속 쓴다.
- 공식을 바꾸면 `FORMULA_VERSION` 을 올린다. 올리지 않으면 게임이 폴더를 다시 받지 않는다.

### 원본과 다른 것

- JSON 이 128단계보다 깊거나 짝이 없는 서로게이트가 있으면 사본은 `not_json`, 등록은 `body` 의 400 이다. 원본은 읽는다.
- `blocked` 의 맨 앞 폴더에 쓰는 `blocked-sp12.json` 은 원본 파일에서 출처를 적은 칸을 뺐다. 답에는 나오지 않던 칸이다.

### 원본과 견준 자료

골든의 정의는 `tools/compare/src/apps/rbms/{table,rating}-golden.ts` 다. 주소의 비교 항목은 같은 폴더의 `cases/table.ts` 이고, 자료는 `table-seed.sql`(원본)과 `table-hub-seed.sql` 이다.

## 9. 코스와 단위

| 주소 | 하는 일 |
| --- | --- |
| `POST /courses` | 게임이 코스의 결과를 낸다. 새 판은 201, 이미 있는 판은 200 |
| `GET /courses/{courseHash}`, `GET /courses/{courseHash}/ranking` | 코스 하나와 순위 |
| `GET /fe/courses`, `GET /fe/courses/{courseHash}/catalog` | 묶음마다의 코스 목록과 코스 하나의 출처, 단위, 곡 |
| `GET /fe/me/dans`, `PUT /fe/me/dans/display` | 내 단위와 남에게 보일 단위 |

쓰지 않는 `POST /courses/{courseHash}/scores`, `GET /courses/{courseHash}/best`, `POST /courses/meta` 는 만들지 않았다.

- **코스의 id 는 게임이 스스로 계산한 값과 바이트까지 같아야 한다.** 이름을 다듬지 않고, 곡은 SHA-256 이 있으면 그것을, 없으면 MD5 를 쓴다(`definition::course_hash`).
- 같은 판은 계정, 코스, `played_at` 의 밀리초가 모두 같은 것이다. 곡 하나의 기록은 초로 비교하지만 코스는 다르다.
- 다시 온 판은 최고 기록과 단위를 마저 맞춘다. 답의 `rank` 는 저장된 판의 것이고 `ranked` 와 `flags` 는 이번에 온 본문으로 정한다.
- 판을 저장하는 문장과 최고 기록을 고치는 문장을 한 트랜잭션에 넣지 않는다. 먼저 잡은 잠금 때문에 서로 기다리게 된다. 최고 기록의 `updated_at` 은 동점의 순서를 정하므로 고칠 때마다 적는다.
- 게임은 코스에 빌드 해시를 보내지 않는다. `RBMS_REQUIRE_BUILD_HASH` 를 켜면 모든 코스가 400 이 된다.
- 단위를 판정하지 못해도 코스의 결과는 받는다. 기록이 거절된 것으로 남지 않게 하기 위해서다. `eligibility::judge` 의 검사 순서는 원본과 같다.
- 단위는 처음 얻은 판의 것이 남는다. 도움을 받아 얻은 단위는 따로 세고 이름 앞에 `A-` 가 붙는다.
- 출처가 더는 싣지 않는 코스는 지우지 않고 `active` 만 끈다. 단위도 남는다.

서버에서 실행하는 명령이다. `--check` 는 수만 보이고 아무것도 바꾸지 않는다. 원본의 자료를 옮긴 DB 에서는 대개 바뀔 것이 없다.

```bash
/hub rbms-courses [--check]   # 실행 파일에 든 GENOSIDE 2018 의 코스 44개를 저장한다
/hub rbms-dans [--check]      # 저장된 판을 오래된 것부터 다시 판정해 빠진 단위를 준다
```

## 10. AI

플레이어가 자기 키를 등록해 쓴다. 공급자는 Anthropic, OpenAI, Ollama 다. 키는 hub 의 `ai_providers` 한 표에 있고 콘솔, 메일, 메모, 여행과 함께 쓴다(`src/ai/key.rs`, 사용자 결정 2026-12-30). 모델과 한도, 기록은 게임 계정마다 따로다. 요청 본문은 원본과 글자까지 같다.

### 10.1 공통으로 되어 있는 것

| 파일(`src/rbms/ai`) | 하는 일 |
| --- | --- |
| `provider/` | 공급자 셋의 요청과 답. 실패를 열 가지로 나눈다. 키를 확인하고 모델을 부르는 일은 15초, 답은 240초까지 기다린다. 다시 시도하지 않고, 다른 주소로 보내는 답은 따라가지 않는다 |
| `shape.rs` | 답의 형식. 공급자에게 보내는 JSON Schema 를 만들고, 받은 답을 같은 것으로 검사한다 |
| `secret_box.rs` | 예전에 `rbms_ai_credential` 에 저장한 키를 읽는다. 게임 계정의 id 와 공급자에 묶여 있어 id 를 바꾸면 풀리지 않는다. 새로 잠그지는 않는다 |
| `credential.rs`, `setting.rs`, `usage.rs` | 키, 한도와 설정, 하루 횟수와 토큰, 진행 중인 자리. 날짜는 UTC 다 |
| `feature.rs` | 실행기. 저장된 답을 찾고, 부르고, 저장한다 |
| `prompt.rs` | 지시문의 공통 문장, 답의 글자 다듬기, 화면의 언어. 머리글 `X-Site-Language`(`ko`, `en`, `ja`), 쿠키 `NEXT_LOCALE`, `Accept-Language` 순으로 보고 모르는 값이면 다음 것을 본다. 쿠키는 모든 탭이 함께 쓰므로 화면은 머리글을 보낸다 |

- 답을 부르는 순서: 키와 모델을 고른다 → 같은 입력의 저장된 답이 있으면 그것을 준다 → 월 토큰, 동시에 도는 수, 하루 횟수 순으로 한도를 본다 → 부른다 → 토큰을 세고 자리를 돌려준다 → 검사하고 저장한다. 실패는 저장하지 않는다.
- 부르기 시작한 답은 사람이 떠나도 끝까지 받아 저장한다. 키의 등록과 확인, 모델 목록도 같다. 서버가 끝나면 끊기고, 그때 잡은 자리는 5분 뒤에 풀린다.
- 입력의 해시는 원본과 같다. 원본이 저장한 답도 지금 결과로 보인다. digest 의 칸 이름과 값이 원본과 같아야 한다. 칸의 순서는 해시에 들지 않지만 공급자에게 보내는 글자에는 들어간다.
- 키의 주인은 게임 계정이 아니라 hub 사용자다. 이은 hub 사용자가 없는 게임 계정은 키를 등록할 수 없고 409 `HUB_ACCOUNT_REQUIRED` 를 받는다. 목록은 빈 채로 보인다.
- 횟수와 토큰은 hub 의 `ai_usage` 에 이은 사용자의 것으로 적는다(`src/ai/usage.rs`). 메일과 메모, 여행이 쓴 것도 같은 표에 있지만 `consumer` 가 달라 이 한도에는 들지 않는다. 옛 표 `rbms_ai_usage` 는 이제 쓰지 않는다.
- 키를 지우면 다른 앱에서도 없어진다. 키를 바꾸면 이 게임 계정이 고른 모델은 비운다. 모델은 `rbms_ai_model` 에 있다.
- 예전에 저장한 키는 서버가 시작할 때 `ai_providers` 로 옮기고 `moved_at` 을 적는다(`hand_over_keys`). 같은 공급자의 키가 이미 있으면 그것을 두고, 한 번 옮긴 것은 다시 옮기지 않는다. 이은 사용자가 없는 계정의 키는 웹에서 이을 때 옮긴다. 행은 지우지 않는다. `RBMS_AI_CREDENTIAL_KEKS` 와 `RBMS_AI_CREDENTIAL_KEK_CURRENT` 는 `moved_at` 이 빈 행이 없어질 때까지 둔다.

### 10.2 기능을 만드는 방법

기능 하나가 파일 하나다. 폴더의 `mod.rs` 에 모듈을 적고 계산은 `impl Rbms` 의 함수로 둔다.

| 묶음 | 폴더 | 기능 |
| --- | --- | --- |
| S11a | `src/rbms/ai/record/` | `recommend`, `practice_folder`, `goal`, `weekly`, `record_query` |
| S11b | `src/rbms/ai/play/` | `report`, `coach`, `compare`, `judge_habit`, `gauge_advice` |
| S12 | `src/rbms/training/` | 훈련 계획 |

상대의 폴더는 쓰지 않는다. 함께 쓰는 것은 `table_progress.rs`(S11a)와 `weakness_profile.rs`(S11b) 둘이다. 둘 다 만들었고 쓰는 법은 14절에 있다. 모양을 바꿔야 하면 상대 묶음도 고쳐야 한다.

```rust
/// 답의 형식과 그것을 담는 타입. 칸의 이름과 순서가 같아야 한다.
#[derive(Serialize, Deserialize)]
struct Recommendation {
    summary: String,
    picks: Vec<Pick>,
}

impl Output for Recommendation {
    const SHAPE: Shape = Shape::Object(&[("summary", Shape::Text), ("picks", Shape::List(&PICK))]);
}

fn feature(language: Language) -> Feature {
    Feature {
        name: "recommend",
        analysis_version: 1,
        prompt_version: 3,
        system: prompt(language),
        schema_name: "chart_recommendations",
        max_output_tokens: 8000,
        effort: Some(Effort::Low),
    }
}

let subject = Subject { account_id: &account.id, key: &subject_key };
// GET: 저장된 마지막 답. 공급자를 부르지 않는다. 입력이 달라졌으면 is_current 가 false 다.
let ai: Option<Interpretation<Recommendation>> = self.ai.last_interpretation(&feature, subject, &digest).await?;
// POST: 같은 입력의 답이 없을 때만 부른다. 마지막 인자는 답을 거른다. None 이면 502 AI_OUTPUT_INVALID 이고 저장하지 않는다.
let ai = self.ai.interpret(&feature, subject, &digest, move |output| refine(output, &keys)).await?;
```

- 해석할 기록이 모자라면 부르기 전에 `Err(not_enough_data("traced_plays"))` 를 돌려준다. 모자란 것의 이름은 로그에만 남는다.
- `digest` 는 `serde_json::Value` 다. 구조체를 `to_value` 로 바꾸면 칸의 순서가 남는다. 원본에서 `undefined` 인 칸은 빼고 `null` 인 칸은 넣는다.
- `Shape` 에는 원본의 기능이 쓰는 것만 있다. `Line(n)` 은 zod 의 `trim().max(n)`, `Filled(item, n)` 은 `min(1).max(n)` 이다. 비어도 되는 칸은 없다. 세 공급자가 함께 받는 형식이 아니기 때문이다.
- 언어는 핸들러에서 추출기 `Language` 로 받는다. 쿠키 `NEXT_LOCALE`, `Accept-Language`, 한국어 순서다. 언어를 주소로 나눈 화면은 요청에 `Accept-Language` 를 직접 적어야 한다.
- 한도는 답을 읽을 때 `Limit::AiFeature`, 부를 때 `Limit::AiFeatureRun` 이고 열쇠는 계정의 id 와 기능의 이름이다. 목표와 폴더를 저장하는 주소는 원본대로 `AiSettingWrite` 와 `FolderWrite` 를 쓴다. 본문의 상한은 `limits::body` 의 `AI`, `AI_RECORD_QUERY`, `AI_PRACTICE_FOLDER` 다.
- 시험은 `ai::testing::AiServer` 로 한다. `register` 로 키를 넣고 `stand_in.reply_with` 로 공급자의 답을 정한다. 기능마다 `assert_original::<Recommendation>(&feature(language), language)` 로 지시문, 형식, 버전, 해시를 원본과 견준다. 11개 기능의 세 언어가 모두 `tools/compare/golden/rbms/ai-feature.json` 에 있다.

## 11. 폴더

| 주소 | 하는 일 |
| --- | --- |
| `GET /fe/me/folders`, `POST /fe/me/folders` | 화면. 목록과 만들기(201) |
| `PUT /fe/me/folders/order` | 폴더 모두의 새 순서. 지금 있는 것과 다르면 400 `set_mismatch` |
| `GET`, `PATCH`, `DELETE /fe/me/folders/{folderId}` | 폴더 하나와 곡, 이름과 설명, 지우기(204) |
| `POST`, `PUT /fe/me/folders/{folderId}/items`, `POST …/items/remove` | 곡 더하기(500곡까지), 통째로 저장(2,000곡까지), 빼기 |
| `GET /fe/me/folders/containing/{hash}` | 그 MD5 의 곡이 든 폴더의 id |
| `GET /players/{playerId}/folders`, `…/folders/{folderId}` | 게임. 본인만 읽는다. 봉투가 없고 목록 끝에 수치 폴더 둘이 붙는다 |

쓰지 않는 `POST …/import`, `PUT …/items/order`, `PATCH …/items/{md5}` 는 만들지 않았다.

- **무엇이든 바뀌면 `updated_at` 이 전보다 커져야 한다.** 게임은 이 값이 그대로면 폴더를 다시 받지 않는다. 새 값은 `max(지금, 이전 + 1)` 이다. 폴더를 지워 뒤의 폴더가 당겨질 때만 그대로 둔다. 자리는 목록에 나온다.
- 쓰기는 모두 `change_folders` 안에서 `begin_folder_change` 로 시작한다. 앞의 함수가 DB 연결을 잡기 전에 자리를 얻는다. 한꺼번에 둘까지 저장하고, 3초 안에 자리가 나지 않으면 503 이다. 남은 연결은 점수 제출과 읽기가 쓴다. 계정의 행을 잠그므로 한 사람의 폴더는 한 번에 하나만 바뀐다. 폴더 50개, 폴더마다 2,000곡, 한 사람 20,000곡을 세는 일과 저장이 한 트랜잭션 안에 있다. 폴더의 표를 다른 곳에서 직접 고치지 않는다.
- 통째로 저장할 때 `base_updated_at` 이 지금과 다르면 409 `IR_FOLDER_CONFLICT` 이고 아무것도 바뀌지 않는다. 이름이 겹치면 409 `IR_FOLDER_NAME_TAKEN` 이고 곡도 그대로다. DB 는 대소문자와 악센트가 다른 이름을 같게 본다.
- 새로 넣는 곡의 제목과 작곡가는 친 사람이 있는 곡, 내장 난이도표, 보낸 값의 순서로 채운다. 이미 든 곡은 통째로 저장해도 메모만 바뀐다.
- 폴더 하나를 읽을 때 시각을 먼저, 곡을 나중에 읽는다. 거꾸로 하면 게임이 새 시각에 옛 곡을 붙여 보관한다.
- `download_url` 은 그 사람에게 만들어 준 훈련곡에만 있고 다른 곡에는 칸이 없다. 게임은 `null` 을 읽지 못한다. 주소는 `RBMS_PUBLIC_URL` 과 `folder::download_path` 로 만들고, 게임이 저장해 두므로 바꾸지 않는다.
- 본문은 `Kind::Folder` 로 한꺼번에 4 MiB 까지, 읽는 폴더는 모두 합해 8,000곡까지 들고 있는다. 넘으면 3초 기다린 뒤 503 이다. 읽는 폴더의 자리는 답을 다 보낼 때까지 잡으므로 nginx 의 응답 버퍼(`proxy_buffering`, 기본값)를 켜 둔다.

다른 묶음이 부르는 함수다. 글자는 부르는 쪽이 NFC 로 바꾸고 길이를 맞춘다. 고치는 함수는 자리가 없으면 `ServiceUnavailable` 로 실패하고 아무것도 바꾸지 않는다. 다른 트랜잭션을 연 채로 부르지 않는다.

| 함수 | 하는 일 |
| --- | --- |
| `create_folder(account_id, name, description)` | 만들고 id 를 준다. 이름이 겹치면 `IrFolderNameTaken`, 50개를 넘으면 `IrFolderLimitExceeded` |
| `add_to_folder(account_id, folder_id, items)` | 없는 곡만 끝에 더한다. 넘치면 하나도 넣지 않는다 |
| `replace_folder(account_id, folder_id, &FolderContent)` | 통째로 바꾼다. `base_updated_at` 을 넣으면 그 사이에 바뀐 폴더를 덮지 않는다. 폴더마다의 2,000곡은 원본처럼 화면의 본문에서만 본다 |
| `remove_folder(account_id, folder_id)` | 지운다. 없으면 `false` |
| `folder(account_id, folder_id, origin)`, `folders(account_id)` | 폴더 하나와 목록. `origin` 이 `None` 이면 `download_url` 이 없다. 자리가 있는지는 `folders` 의 수와 `folder::MAX_FOLDERS` 를 견준다 |

원본과 다른 것이다.

- 동시에 만들어도 50개와 20,000곡을 넘지 않는다.
- 곡 빼기, 이름 바꾸기, 순서 바꾸기가 겹쳐도 `updated_at` 이 뒤로 가지 않는다.
- 계정의 행을 잠그므로, 폴더를 저장하는 동안 온 같은 사람의 점수는 그 저장이 끝난 뒤에 들어간다. 점수의 외래 키가 같은 행을 본다. 원본은 폴더의 행만 잠갔다.
- 저장이 몰리면 503 이다. 원본은 자리가 날 때까지 기다렸다. 429 와 503 에 `Retry-After` 가 있다.
- 본문에 같은 이름의 칸이 두 번 있거나 짝 없는 서로게이트가 있으면 201 대신 400 이다. 화면은 이런 본문을 만들지 않는다.

골든의 정의는 `tools/compare/src/apps/rbms/folder-golden.ts`, 주소의 비교 항목은 `cases/folders.ts`, 자료는 `folder-seed.sql`(원본)과 `folder-hub-seed.sql`, 표의 이름은 `folder-tables.ts` 다. 사람은 `play-seed.sql` 의 것을 쓴다.

## 12. 추적과 곡 패턴

추적은 게임이 노트마다 어떻게 판정했는지를 적은 기록이고, 곡 패턴은 관리자가 올린 곡의 노트 배치다. **둘 다 어떤 주소로도 돌려주지 않는다.** 여기에서 계산한 수만 밖으로 나간다.

| 주소 | 누가 | 하는 일 |
| --- | --- | --- |
| `POST /charts/{hash}/traces` | 게임 | 추적을 저장하고 분석한다. 새로 저장하면 201, 그 점수에 이미 있으면 본문과 관계없이 200 |
| `GET`, `PUT /fe/me/traces/sharing` | 웹 | 라이벌에게 구간의 결과를 보일지. 처음에는 끈 상태다 |
| `PUT /admin/chart-patterns/{md5}` | 스크립트 | 곡 패턴을 저장한다. 새 것은 201, 바뀌었거나 같으면 200 |
| `GET /admin/chart-patterns/coverage` | 스크립트 | 내장된 난이도표의 곡 가운데 패턴이 있는 수와 없는 곡 |
| `POST /admin/chart-patterns/recompute`, `/admin/traces/recompute` | 스크립트 | 옛 버전의 결과를 다시 계산한다. `{ limit, after }` 를 보내고 답의 `next_after` 를 다음 `after` 로 쓴다 |
| `GET /admin/traces/usage` | 스크립트 | 추적의 양과 다시 계산할 분석의 수 |

쓰는 곳이 없던 `GET /fe/me/traces/usage` 는 만들지 않았다.

- 추적을 받는 순서는 토큰, 한도, 주소의 해시, 본문, 차단된 곡, 점수(남의 것이면 404), 이미 있는 추적, 점수와의 대조다. 게임은 4xx 를 받은 추적을 다시 보내지 않으므로 이 순서와 이유(`details.field`, `reason`)를 바꾸지 않는다.
- 대조에는 허용 오차가 없다(`trace/check.rs`). 도달하지 못한 노트는 플레이어가 나간 판이면 POOR 로 세고 게이지가 비어 끝난 판이면 세지 않는다. POPN_9K 는 BAD 와 POOR 를 비교하지 않는다.
- 게이지의 값은 f64 로 읽는다. f32 로 읽고 다시 쓰면 글자가 달라져 결과도 원본과 달라진다.
- 저장하는 글자는 원본의 `JSON.stringify` 와 바이트까지 같다. 칸의 순서를 바꾸면 `byte_size` 와 패턴의 `content_hash` 가 달라진다. 압축한 바이트는 다를 수 있다.
- **분석이 실패해도 추적은 남는다.** 답은 201 이고 `analysis` 가 `pending` 이다. 다음에 읽거나 다시 계산할 때 또 해 본다.
- 읽을 수 없는 추적은 `rbms_play_analysis` 에 `pattern_join = 'failed'` 로 표시하고, 분석의 버전이 오를 때까지 건드리지 않는다.
- 결과의 모양이나 계산을 바꾸면 `analysis/constants.rs` 의 버전을 올리고 위의 두 주소로 다시 계산한다. 패턴을 먼저, 추적을 나중에 한다.
- 답의 `storage.level` 은 그 사람의 추적이 5,000개와 512 MiB 에 얼마나 가까운지다. 90% 부터 `near`, 넘으면 `over` 다.

### 메모리

| 것 | 한꺼번에 | 자리를 돌려주는 때 |
| --- | --- | --- |
| 추적의 본문 | 8 MiB(가장 큰 것 네 개) | 분석까지 끝났을 때 |
| 패턴의 본문 | 8 MiB | 저장이 끝났을 때 |
| 분석한 판의 목록 | 3개, 한 계정에서 하나 | `AnalyzedPlays` 를 놓았을 때 |

- 추적의 본문은 `receive_trace` 로 받는다. 한 계정에서 한 번에 하나씩 도착하고, 다음 것은 앞의 것이 다 올 때까지 3초를 기다린 뒤 503 을 받는다. 게임은 추적을 하나씩 보낸다.
- 추적의 분석은 `Lane::Large` 라서 하나씩 돈다. 열은 정해진 길이를 넘는 순간 읽기를 멈춘다.
- 친 게이지의 표본이 20,000개(약 2시간 45분)를 넘거나 요약의 글자가 1 MiB 를 넘으면 분석이 실패한 것으로 본다. 노트 64,000개인 판의 요약도 100 KB 를 넘지 않는다. 지어낸 추적 하나가 분석에 수백 MiB, 요약에 10 MiB 를 쓸 수 있고, 약점 프로필은 요약을 300개까지 함께 읽는다.
- 목록 하나는 요약의 글자를 24 MiB 까지 읽는다. 요약은 10개씩 읽고, 넘으면 더 읽지 않고 나머지를 `oversized` 로 센다. `stale` 은 옛 버전이라 빠진 판이다. 다음에 읽으면 줄어든다.
- 목록의 자리는 `room.plays(account_id)` 로 얻는다. 같은 계정의 다음 목록은 앞의 것을 놓을 때까지 3초를 기다린 뒤 503 을 받는다. **한 계정의 목록 둘을 함께 들지 않는다.**

### 다음 묶음이 읽는 함수

모두 `Rbms` 의 함수이고 형식은 `rbms::trace` 에 있다. 추적과 패턴의 표를 직접 읽지 않는다.

| 함수 | 주는 것 | 쓰는 묶음 |
| --- | --- | --- |
| `recent_plays(account_id, limit)` | 최근의 판. 자동 연주는 뺀다 | S11b 보고서, 게이지 |
| `plays_since(account_id, since, limit)` | 그 시각 뒤에 친 판 가운데 노트별 수치가 있는 것(7키) | S11b 약점 프로필, S11a 주간 요약 |
| `plays_of_scores(account_id, score_ids)` | 점수마다의 판. 순서가 없다 | S11b 판정 습관, S12 |
| `play_of_score(account_id, score_id)` | 점수 하나의 판 | S11b 코치, 비교 |
| `best_play(account_id, chart_sha256, is_scratch_auto, except_score_id)` | 그 곡에서 EX 가 가장 높은 판 | S11b 비교 |
| `rival_segments(account_id, rival_id, chart_sha256, is_scratch_auto)` | 라이벌의 구간별 결과. 서로 라이벌이고 상대가 공유를 켰을 때만 | S11b 비교 |
| `plays_fingerprint(account_id, since)` | 저장한 프로필을 다시 써도 되는지 정하는 네 값 | S11b 약점 프로필 |
| `trace_count(account_id, chart_sha256)` | 그 곡의 추적 수 | S12 삭제 |
| `chart_features(md5s)` | 곡의 특징과 옛 버전인지. `tag_shares()` 가 태그마다의 비율이다 | S11a `chart_tags`, S12 |
| `store_pattern(PreparedPattern::read(json)?, account_id)` | 패턴을 저장한다. `read` 는 `heavy::run` 에서 부른다 | S12 |

- 판의 분석이 없거나 옛 버전이면 읽으면서 다시 계산한다. 한 번에 열 판까지이고 나머지는 `stale`, 분석할 수 없는 판은 `failed` 로 센다. 오류로 끝나지 않는다. 곡의 특징도 열 곡까지 다시 계산한다.
- 다른 목록을 읽기 전에 앞의 `AnalyzedPlays` 를 놓는다. 여러 사람이 하나씩 들고 둘째를 기다리면 모두 503 이 된다.
- 프로필의 표(`rbms_play_profile`)는 S11b 가 읽고 쓴다.

### 원본과 다른 것

| 것 | 이유 |
| --- | --- |
| DB 오류나 차례를 얻지 못해 분석하지 못한 추적은 실패로 표시하지 않는다 | 원본은 이때도 표시해 버전이 오를 때까지 다시 해 보지 않았다. 여기에는 원본에 없던 시간 제한이 있다 |
| 게이지의 표본이나 요약이 너무 큰 추적은 저장만 하고 분석하지 않는다 | 위의 메모리 규칙. 게임이 만드는 추적은 여기에 닿지 않는다 |
| 이름이 같은 칸이 두 번 있는 본문은 400 이다. 원본은 뒤의 값을 읽었다 | 게임은 이런 본문을 만들지 않는다 |
| UTF-8 이 깨진 본문의 코드는 `VALIDATION_ERROR` 다. 원본은 `IR_TRACE_MISMATCH` 였고 둘 다 400 이다 | 본문을 읽는 방법이 앱 전체에서 같다 |
| 한 계정의 추적은 한 번에 하나씩 받는다 | 위의 메모리 규칙 |
| 너무 큰 추적(413)도 한도에 센다 | 게임은 2 MiB 를 넘는 추적을 보내지 않는다 |
| `uploaded_by_account_id` 는 관리자에게 이어진 게임 계정이고 없으면 비어 있다 | 스크립트가 hub 의 토큰을 쓴다 |

### 원본과 견준 자료

골든의 정의는 `tools/compare/src/apps/rbms/trace-golden.ts`, 주소의 비교 항목은 `cases/trace.ts`, 표의 이름은 `trace-tables.ts` 다. 자료는 `trace-seed.sql`(원본)과 `trace-hub-seed.sql` 이고 사람은 `play-seed.sql` 의 것을 쓴다.

## 13. 공개 조회와 대시보드

모두 `/fe` 아래의 `GET` 이고 봉투로 감싼다. 공개 조회는 방문자마다 `Limit::PublicRead`, 대시보드는 계정마다 `Limit::Dashboard` 하나를 함께 쓴다. 틀린 쿼리도 세도록 핸들러가 쿼리를 `Result` 로 받아 한도 다음에 본다.

| 주소 | 답 |
| --- | --- |
| `/fe/charts/search` | 곡 검색. 빈 제목은 묶인 표에서 찾아 채우고, 그 제목으로도 찾는다 |
| `/fe/charts/{hash}/leaderboard` | 곡, 순위 50개, 곡을 실은 난이도표 `tables` |
| `/fe/activity/recent`, `/fe/players/{playerId}/recent` | 최근 판. 앞의 것은 순위에 드는 판만, 뒤의 것은 전부 |
| `/fe/players/{playerId}/stats`, `rating`, `play-days` | 램프 수, 실력 수치, 30일의 플레이 |
| `/fe/leaderboards/players`, `/fe/stats/summary` | 순위표, 전체 수 |
| `/fe/me/dashboard/{overview,calendar,courses,rivals,replays}`, `/fe/me/dashboard/tables/{tableId}/progress` | 웹에 로그인한 사람의 것. 게임의 토큰으로는 401 이다 |

- **`tables` 는 원본의 답에 없다.** 원본은 화면이 직접 찾았다. 모양은 `[{ table_id, name, symbol, level, level_index }]` 이고 원본처럼 묶인 표(`insane1`)만 본다. `level_index` 는 `/fe/tables/{tableId}` 의 `levels` 에서 그 레벨의 자리다. 화면이 레벨의 닻(`lv-other-<자리>`)을 만들 때 쓴다. 아무도 치지 않은 곡은 `chart` 가 `null` 이지만 `tables` 는 나온다.
- **하루는 한국 시간의 자정에 시작한다**(`src/rbms/browse/play_days.rs` 의 `Window`). 서버는 플레이 시간을 모른다. 앞 판이 끝난 지 10분 안에 끝난 판은 그 간격, 나머지는 2분으로 센다. 오늘 판이 없어도 어제까지의 연속은 끊기지 않는다. 한 주는 월요일에 시작한다.
- 일반과 자동 스크래치 가운데 나은 기록만 셀 때는 매크로 `is_better_result!` 를 SQL 에 붙인다. 코스의 기록에도 쓴다.
- 순위표와 대시보드의 순위는 모든 사람의 수를 함께 센 것 하나에서 나온다(`browse/leaderboard.rs`). 60초 두고 함께 온 요청은 한 번만 센다. 실력 수치도 이때 함께 60초 둔다. `forget_rank_points` 는 이것을 버리지 않는다. 게임이 점수를 이어서 보내는 동안 열 때마다 모두를 다시 세지 않게 하기 위해서다. 그래서 새 점수는 최대 60초 늦게 보인다. 새로 세지 못하면 마지막으로 센 것을 한 시간까지 준다. 처음 온 사람이 떠나도 끝까지 센다. 정렬과 쪽 나누기는 메모리에서 한다. 단위는 두지 않고 매번 읽는다.
- 원본은 값이 같은 곡과 같은 시각의 판에 순서를 정하지 않아 쪽을 넘길 때 겹치거나 빠질 수 있다. 여기서는 해시와 id 로 끝까지 정한다. 실력 수치가 같은 사람은 클리어한 곡, 친 곡, 아이디 순이다.
- 글자가 되지 않는 주소(`/fe/players/%FF/stats`)는 500 대신 404 다.
- 모두를 세는 두 조회(`browse/leaderboard.rs` 의 `SELECT_PLAYERS`, `rating/mod.rs` 의 `read_bests`)만 매크로 `patiently!` 로 조회 제한을 30초로 늘렸다. 60만 판, 최고 기록 48만 개를 넣은 로컬 DB(디버그 빌드)에서 순위표의 첫 답이 19초였다. 사람만 세면 3.4초였다.
- `/fe/activity/recent` 는 `STRAIGHT_JOIN` 으로 판부터 읽는다. 판이 많아지면 MySQL 이 계정부터 읽어 모든 판을 정렬하기 때문이다. 60만 판에서 2.2초가 0.4밀리초로 줄었다. 색인은 이미 있는 `rbms_score_recent_idx` 를 쓴다.

원본과 견주는 항목은 `cases/browse.ts`, 자료는 `browse-seed.sql`(원본)과 `browse-hub-seed.sql` 이다. 사람은 play 의 시드, 코스는 course 의 시드에 있어 그 뒤에 넣는다. 골든의 정의는 `browse-golden.ts` 다(`play-days`, `dashboard-grades`, `dashboard-table`).

## 14. AI 기능이 함께 쓰는 계산

| 함수(`Rbms`) | 주는 것 |
| --- | --- |
| `level_summary(account_id)` | 내장 난이도표의 레벨마다 곡, 친 곡, 클리어, 하드 이상의 수와 다음에 도전할 레벨의 자리 |
| `chart_tags(md5s)` | 패턴이 있는 곡의 태그마다의 비율과 옛 버전인지. 없는 곡은 빠진다 |
| `level_label(md5)` | `★12` 같은 이름. 표에 없으면 `None` 이고 대문자 해시는 찾지 못한다 |
| `weakness_profile(account_id)` | 최근 90일의 약점 프로필과 그 지문, 계산한 시각 |
| `measure_weaknesses(account_id, since, keys)` | 그 시각 뒤의 판만으로 잰 값. 판이 모자란 키는 `None` 이고 저장하지 않는다 |
| `profile_digest(&profile)` | 공급자에게 보낼 프로필의 요약. `Rbms` 의 함수가 아니라 `ai::weakness_profile` 의 함수다 |

- 표에 두 번 나온 곡은 처음 나온 레벨에서 한 번만 센다. 다음에 도전할 레벨은 클리어가 절반 이상인 가장 높은 레벨의 다음이다. 그 아래에 치지 않은 레벨이 있어도 내려가지 않는다.
- 곡의 밀도, 태그의 짝, BPM 은 `chart_tags` 에 없다. 필요하면 `chart_features` 를 한 번 부르고 거기서 `tag_shares()` 도 읽는다. 둘을 함께 부르면 같은 행을 두 번 읽는다.
- 프로필은 `rbms_play_profile` 에 사람마다 하나 둔다. 지문은 버전 셋, 창이 시작하는 UTC 날짜, 분석한 판의 수와 마지막 시각 둘, 훈련곡의 수로 만든다. 원본의 지문과 같아서 원본이 저장한 프로필도 그대로 읽는다. 하나라도 바뀌면 다시 계산한다.
- 옛 버전이라 빠진 판(`AnalyzedPlays` 의 `stale`)이 있으면 저장하지 않는다. 다음에 읽을 때 이어서 분석한다. 요약이 커서 빠진 판(`oversized`)은 다시 읽어도 같으므로 저장한다. 화면의 `window.stale` 은 둘을 더한 수다.
- 지문은 판을 읽기 전에 만든다. 계산하는 동안 들어온 판은 다음에 읽을 때 센다. 읽으면서 다시 분석한 판이 있을 때만 읽은 뒤에 다시 만든다.
- 프로필을 화면에 줄 때는 `analysis::to_json` 으로 쓴다. 그냥 쓰면 `12` 가 `12.0` 이 된다.
- 최신 판 300개까지 읽는다. 저장된 프로필이 없을 때만 `room.plays(account_id)` 의 자리를 얻고, 저장한 뒤에 놓는다. 같은 계정이 함께 부르면 하나만 계산하고 나머지는 저장된 것을 읽는다. **다른 판의 목록을 든 채로 부르지 않는다.** 먼저 놓거나 프로필을 먼저 읽는다.

계산하는 동안 프로세스의 메모리다. macOS 의 디버그 빌드에서 300판을 넣고 `ps` 의 RSS 로 쟀다. 처음 값에는 시험용 서버가 들어 있다.

| 한 판 | 요약의 글자 | 한 계정 | 세 계정이 함께 |
| --- | ---: | ---: | ---: |
| 노트 2,000개 | 40 KB | 85 → 114 MiB | 86 → 167 MiB |
| 노트 10,000개 | 73 KB | 97 → 146 MiB | 97 → 203 MiB |

칸마다 프로세스를 새로 띄웠다. 저장된 프로필을 읽을 때는 판을 읽지 않는다.

골든의 정의는 `tools/compare/src/apps/rbms/ai-shared-golden.ts`, 시험은 `src/rbms/ai/shared_tests.rs` 다. 계산하는 동안 들어온 판의 시험은 다른 시험의 자리를 막아서 따로 돌린다: `cargo test --lib -- --ignored --exact rbms::ai::shared_tests::counts_a_play_that_came_while_the_profile_was_made`. 프로필은 `tools/compare/golden/rbms/analysis-*.json` 의 판을 DB 에 넣고 읽어 원본의 결과와 견준다.

## 15. 묶음을 이은 자리

### 표의 갱신에서 단위까지

`refresh_tables` 는 표마다 이 순서로 한다. 원본과 같다.

1. 표를 받아 견주고 사본을 저장한다. 거절하거나 실패했으면 여기서 끝난다. 다른 서버가 먼저 저장한 때도 같다.
2. `course::table::read_table` 로 머리의 코스를 읽고 `catalog::plan` 으로 바뀔 것을 센다. 표가 그대로여도 한다. 앞에서 코스만 실패한 것을 이때 다시 한다.
3. 바뀔 것이 있으면 `catalog::store` 로 저장한다. 미리 보기는 2번에서 멈춘다.
4. 새로 단위를 주게 된 코스가 있으면 `dan::award_for_courses` 로 전에 친 판을 판정한다. 그런 코스가 없으면 답의 `awarded` 는 0 이 아니라 `null` 이다.

2번부터 실패하면 표의 결과는 그대로 두고 `reason` 만 `course_sync_failed` 가 된다. 코스를 저장한 뒤 4번에서 실패하면 다음 갱신은 그 코스를 새것으로 보지 않는다. `/hub rbms-dans` 로 다시 준다.

### 정기 작업과 명령

`rbms/refresh-tables` 가 매일 15:00 UTC 에 돈다. 조회 제한이 긴 `app_databases.jobs` 의 접속을 쓴다. 표 하나가 실패해도 작업은 성공이고, 표마다의 결과가 `job_run.result` 의 `tables` 에 있다. 모든 표를 보지도 못한 때(DB 오류)만 실패다. 원본의 cron 도 이렇게 답했다. 그래서 **계속 실패하는 표는 `JOB_OVERDUE` 로 알려지지 않는다.** 서버의 기록에 `a difficulty table was not copied` 가 `error` 로 남는다.

크게 바뀐 표는 저절로 받아들이지 않는다. 사람이 표를 본 뒤 서버에서 받아들인다.

```bash
/hub rbms-tables --check                  # 날마다의 갱신이 하게 될 일을 보인다. 아무것도 바꾸지 않는다
/hub rbms-tables --accept-large-changes   # 줄거나 많이 바뀐 표도 저장한다
```

표마다 결과와 수를 한 줄로 보인다. 받지 못한 표가 있으면 실패로 끝난다. 거절된 표는 `--accept-large-changes` 에서만 실패다.

### 점수와 코스가 함께 쓰는 것

코스의 램프, 게이지, 배치, 판정 수, 순위의 비교, 표지와 순위 대상, 빌드 확인, 감사 기록, 답의 모양은 모두 `score` 의 것이다. 코스에만 있는 것은 게이지의 계산 방식(`CourseGauge`)과 곡마다의 사실(`StagePlay`)이다.

- 코스의 `extra` 도 `Extra` 로 받는다. 서버가 찾은 `flags`, `scratch_auto`, `assist`, `ranked_without_assist` 는 글자 뒤에 이어 적는다(`Extra::add`). 게임이 같은 이름을 보냈으면 이름이 두 번 나오고, MySQL 은 뒤의 것을 남긴다. 그래서 서버의 값이 이긴다.
- 너무 큰 본문(413)은 코스에서만 거절로 적는다. 원본이 그렇다. 자리가 없어 돌려보낸 것(503)은 적지 않는다.
- 256KB 본문 150개를 한꺼번에 보냈을 때의 최고 메모리는 `extra` 가 큰 본문에서 1,567 MiB 에서 109 MiB 로, 빈 곡으로 채운 본문에서 430 MiB 에서 135 MiB 로 줄었다. 앞은 모두 201, 뒤는 모두 400 이다(macOS, `opt-level = 1`, 2026-12-26). 메모리를 제한한 Linux 에서는 재지 않았다.
- 개수에 상한이 있는 목록은 `deserialize_few`, `deserialize_few_objects` 로 받는다. 상한보다 하나까지만 남기고 나머지는 읽고 버린다. 답의 코드와 `field` 는 다 남길 때와 같다.

### 원본과 견준 자료

`cases/refresh.ts` 가 갱신, 코스 등록, 단위를 원본의 cron 과 견준다. 갱신 전에 친 판 여섯 가운데 둘이 단위를 얻고, 원본이 둘을 주지 않으면 비교가 오류로 멈춘다. 모든 묶음은 `tools/compare/src/apps/rbms/app.ts` 가 잇는다. 묶음마다 시드가 다르다.

## 16. 훈련곡

플레이어의 약점 프로필로 AI 가 구간을 계획하고, 서버가 노트를 놓아 1분짜리 곡을 만든다. 코드는 `src/rbms/training/` 에 있다. `plan` 은 공급자에게 보내는 것, `store` 는 DB, `view` 는 답의 모양이다. 채보의 계산은 `synthesis` 다.

| 주소 | 하는 일 |
| --- | --- |
| `GET`, `POST /fe/me/ai/training-charts` | 목록과 만들기(201). 본문은 `{ focus_key, intensity }` 뿐이고 1 KiB 까지다 |
| `GET`, `DELETE /fe/me/ai/training-charts/{id}` | 곡 하나와 그 곡의 판, 지우기 |
| `GET /fe/me/ai/training-charts/{id}/removal` | 지우면 없어질 것과 남을 것의 수 |
| `GET /training/{id}/chart.zip` | 게임이 받는 파일. 로그인이 없고 id 를 아는 사람은 누구나 받는다 |

- 위의 다섯은 웹 세션만 받고 `Limit::AiTraining` 하나를 함께 센다. 남의 곡, 없는 곡, 모양이 틀린 id 는 모두 404 `TRAINING_CHART_NOT_FOUND` 다.
- **내려받기 주소, 파일의 이름, 머리글을 바꾸지 않는다.** 게임은 폴더에서 읽은 주소를 저장해 두고, 폴더가 바뀌지 않으면 다시 묻지 않는다. id 는 비밀이라서 요청 기록에서는 내려받기 주소와 웹의 주소 모두에서 가린다(`log_capture.rs` 의 `TOKEN_PREFIXES`). zip 은 저장된 BMS 로 받을 때마다 만들고, 한 번 더 압축하지 않아 `Content-Length` 가 남는다(`src/routes/mod.rs` 의 `COMPRESSED_ALREADY`).
- 만들기는 곡의 수, AI 키, 폴더의 자리, 판의 수, 훈련할 약점 순으로 거절한다. 모두 공급자를 부르기 전이다.
- **공급자를 부르기 시작하면 사람이 떠나도 저장까지 끝낸다.** 답은 먼저 `rbms_ai_result` 에 남는다. 그 뒤에 저장하지 못했으면 다시 눌렀을 때 같은 답으로 만들고 공급자를 또 부르지 않는다. 그 사이에 새 판을 올렸거나 다른 곡을 만들었으면 입력이 달라져 새로 부른다. 계산이나 폴더의 자리가 없으면 여덟 번까지 기다린다(`insist`).
- 사용자마다 20곡이다. 저장할 때 계정의 행을 먼저 잠그고 세므로 동시에 만들어도 넘지 않는다. 진 쪽은 409 `TRAINING_CHART_LIMIT` 이다.
- 곡을 저장한 뒤에 폴더와 패턴을 만든다. 둘은 실패해도 곡은 남고 로그만 남긴다. 폴더에 빠진 곡은 다음 곡을 만들 때 함께 들어간다. 폴더의 이름은 처음 만든 화면의 언어로 정하고, 같은 이름이 있으면 UTC 날짜를 붙인다.
- 곡을 지워도 점수, 추적, 리플레이, 패턴은 남는다.
- 전후 비교의 `before` 는 만들 때 저장한 프로필의 값이고 `after` 는 그 뒤의 판만으로 잰 값이다. 볼 때마다 판을 다시 읽으므로 같은 계정의 다른 AI 화면과 겹치면 503 이 될 수 있다.

원본과 다른 것이다.

- 지울 때 폴더에서 먼저 빼고 곡을 나중에 지운다. 폴더의 자리가 없어 503 이 나도 다시 지울 수 있다. 원본은 곡을 먼저 지웠다. 그 사이에 만든 다른 곡이 이 곡을 폴더에 다시 넣을 수 있어, 곡을 지운 뒤 한 번 더 빼고 폴더를 채운 쪽도 없어진 곡을 뺀다. 이 단계의 실패는 로그만 남긴다.
- 방금 만든 곡의 답은 판과 전후 비교를 읽지 않고 빈 값으로 준다. 원본은 읽었지만 새 곡에는 판이 없다. 읽다가 실패하면 저장된 곡이 실패로 보여 한 번 더 만들게 된다.
- 폴더와 패턴의 저장이 실패한 것 말고, 폴더가 가득 차 넣지 못한 것도 로그에 남긴다.

골든의 정의는 `tools/compare/src/apps/rbms/training-plan-golden.ts`, 주소의 비교 항목은 `cases/training.ts`, 표의 이름은 `training-tables.ts` 다. 자료는 `training-seeds.ts` 가 `.cache` 에 새로 쓴다. 프로필이 최근 90일의 판만 보기 때문이다. 새 곡의 노트는 만든 시각이 정하므로 그 수들은 견주지 않는다(`ignoredFields`). 같은 씨앗의 노트는 `synthesis` 의 골든이 견준다.

## 17. 기록으로 만드는 AI 기능

`src/rbms/ai/record/` 에 있고 주소는 `src/routes/rbms/ai_record.rs` 가 받는다. 모두 웹 세션만 받는다. 난이도표는 내장된 `insane1` 만 쓴다. 다른 표의 이름을 보내면 404 `IR_TABLE_NOT_FOUND` 다.

| 주소(`/fe/me/ai` 아래) | 하는 일 |
| --- | --- |
| `GET`, `POST /recommend` | 다음에 도전할 곡 40개까지. AI 는 그 안에서 고르고 이유를 쓴다 |
| `GET /practice-folder`, `POST /practice-folder/preview` | 추천, 패턴, 목표, 약점 가운데 하나로 고른 곡과 AI 가 제안한 폴더. 폴더는 아직 없다 |
| `POST /practice-folder` | 제안을 폴더로 저장한다. 새로 만들면 201, 같은 제안이면 있던 폴더를 채우고 200 |
| `GET`, `POST /goals`, `DELETE /goals/{goalId}` | 목표. 열 개까지 |
| `GET`, `POST /goals/{goalId}/plan` | 목표에 남은 곡과 주마다의 계획 |
| `GET`, `POST /weekly` | 월요일(UTC)에 시작하는 한 주. `week` 가 없으면 이번 주 |
| `POST /record-query`, `POST /record-query/run` | 질문을 AI 가 조건으로 바꿔 찾는다. 뒤의 것은 사람이 고친 조건으로 찾고 AI 를 부르지 않는다 |

- `GET` 은 서버가 계산한 것과 저장된 마지막 답을 준다. 공급자를 부르는 것은 `POST` 뿐이다. 계산은 DB 를 모르는 함수로 나눠 두었고 공급자에게 보내는 digest 의 글자가 원본과 같은지 골든으로 확인한다.
- 답의 수는 `javascript::json::to_string` 으로 쓴다. 그냥 쓰면 `75` 가 `75.0` 이 된다.
- 글자 수의 상한은 유니코드 문자로 센다(`count_characters`). 원본의 스키마가 그렇게 센다. 질문의 조건 하나의 200자만 `javascript::text::length` 로 센다.
- 제목의 순서는 `compare_texts` 로 정한다. 원본의 `localeCompare` 와 같다. 내장된 표의 모든 제목으로 확인했다.
- 약점은 저장된 프로필에서 읽는다. 추천은 곡을 고를 수 있는 강한 약점 셋까지를 점수에 더하고, 밀도 한계의 1.25배를 넘는 곡은 1점을 뺀다. `focus_keys` 에 없는 약점을 이유로 든 추천은 버린다.
- 목표의 이름(`label`)은 화면의 언어와 관계없이 한국어다. 원본도 같다. digest 에 들어가므로 바꾸면 저장된 계획이 모두 지난 것이 된다.
- 목록의 목표들은 표의 기록, 프로필, 곡의 특징을 한 번만 읽고 함께 쓴다.
- 한 주의 판은 `room.plays` 의 자리를 얻고 읽는다. 많이 치는 사람은 한 주에 수천 판이다. 자리를 돌려준 뒤에 프로필과 노트별 판을 읽는다.
- 질문의 조건은 정해진 항목과 연산만 받고(`record_query/compile.rs`) 값은 모두 바인딩한다(`record_query/records.rs`). 틀린 조건은 오류가 아니라 `issues` 로 알리고 아무것도 찾지 않는다. 계정의 id 는 늘 세션에서 온다.

### 답을 잃지 않는 방법

- AI 의 답은 저장이나 검색보다 먼저 `rbms_ai_result` 에 남는다. 폴더의 저장이 503 이거나 검색이 실패해도 다시 누르면 저장된 답을 쓰고 공급자를 부르지 않는다. 답 자체를 저장하지 못했을 때도 그 요청에는 답을 준다.
- 폴더는 만들기, 제안에 잇기(`rbms_ai_practice_folder`), 채우기의 순서다. 채울 자리가 없어 503 이면 빈 폴더와 이음이 남고, 다시 누르면 그 폴더를 채운다. 이때는 200 `updated` 다. 사람이 떠나도 끝까지 한다.
- 같은 제안이 동시에 오면 이음을 먼저 만든 쪽의 폴더만 남는다.

### 원본과 다른 것

| 것 | 이유 |
| --- | --- |
| 동시에 더해도 목표가 열 개를 넘지 않는다. 더하는 동안 계정의 행을 잠근다 | 원본은 세는 것과 더하는 것이 따로였다 |
| 한 주를 읽는 자리가 없으면 503 | 위의 메모리 규칙 |
| 진 쪽의 빈 폴더를 지우지 못해도 이긴 쪽의 폴더를 준다. 빈 폴더 하나가 남고 로그에 적는다 | 지우는 일도 503 이 될 수 있다 |
| 웹의 본문도 짝 없는 서로게이트가 있거나 같은 이름의 칸이 두 번 나오면 400 | JSON 을 읽는 도구가 다르다. 브라우저도 이런 본문을 보낼 수 있지만 화면에서 만들어지는 길은 찾지 못했다 |

원본과 견주는 항목은 `cases/ai-record.ts` 의 여덟 묶음, 자료는 `ai-record-seed.sql`(원본)과 `ai-record-hub-seed.sql`, 표의 이름은 `ai-record-tables.ts` 다. 사람은 `play-seed.sql` 의 것을 쓴다. 두 서버에 같은 `AI_CREDENTIAL_KEKS` 가 있어야 한다. 비교 도구에서는 원본이 늘 한국어로 답하므로 다른 언어는 골든과 시험으로만 본다. 골든의 정의는 `ai-record-golden.ts` 다.

자료에는 두 주의 노트별 판이 있어서 주간 요약의 타이밍과 약점도 함께 견준다. `ai-record.test.ts` 가 값이 골고루 섞여 있는지 본다. 저장된 키의 암호문은 무작위라 그 조각이 id 처럼 보일 때가 있다. 그래서 `app.ts` 의 `normalize` 에 `RBMS_AI_SECRET_VALUES` 를 넣어 번호를 매기기 전에 지운다.

## 18. 판으로 만드는 AI 기능

모두 `/fe/me/ai` 아래에 있고 웹에 로그인한 게임 계정만 쓴다. `GET` 은 서버가 계산한 것과 저장된 마지막 답을 주고 공급자를 부르지 않는다. `POST` 는 한 번만 부르고 같은 입력의 답이 있으면 그것을 준다.

| 주소 | 파일(`src/rbms/ai/play`) | 읽는 것 |
| --- | --- | --- |
| `GET`, `POST /report` | `report` | 최근 100판, 친 곡의 태그, 내장 난이도표의 레벨, 약점 프로필 |
| `GET`, `POST /judge-habit` | `judge_habit` | 최근 점수 100개와 그 추적, 약점 프로필의 타이밍 |
| `GET`, `POST /gauge-advice` | `gauge_advice` | 최근 100판의 게이지 아홉과 배치, 약점 프로필의 급락 |
| `GET`, `POST /plays/{scoreId}/coach` | `coach` | 내 판 하나. 남의 점수와 없는 점수는 같은 404 다 |
| `GET`, `POST /plays/{scoreId}/compare` | `compare` | 내 판과 다른 판의 구간 32개. `against` 는 `best` 나 `rival` 이고 `GET` 은 쿼리, `POST` 는 본문으로 받는다 |
| `GET /profile` | 14절의 `weakness_profile` | 최근 90일 |

- 순서는 로그인, 한도, 주소의 점수 id, 쿼리나 본문이다. 한도는 기능마다 읽기와 부르기를 따로 센다. 열쇠는 `<계정 id> <기능>` 이다.
- **판의 목록은 하나씩만 든다.** `from_plays` 가 목록을 계산에 넘기고 끝나면 자리까지 놓는다. 그다음에 프로필을 읽는다. 목록에서 남겨야 할 것은 계산의 결과에 담아 나온다. 코치는 프로필을 먼저 읽는다.
- 답의 수와 `digest` 의 수는 자바스크립트처럼 쓴다. 이 기능들은 `Success` 대신 `Shown` 으로 답한다. `Success` 로 쓰면 `12` 가 `12.0` 이 된다.
- `digest` 의 칸은 순서까지 원본과 같다. 순서는 공급자에게 보내는 글자에 들어간다. 이름이 다른 원본의 칸(`analysisVersion` 등)은 실행기가 맞춘다.
- `ANALYSIS_VERSION` 은 둘이다. 판을 읽는 넷은 `play/mod.rs` 의 2, 판정 습관은 자기 파일의 1 이다. 계산의 뜻을 바꾸면 올린다.
- 라이벌의 구간은 서로 라이벌이고 상대가 공유를 켰을 때만 비교한다. 공급자에게는 라이벌이라는 것과 구간의 차이만 보낸다. 점수, 램프, 배치, 아이디는 보내지 않는다. 답의 `score_id` 도 라이벌이면 `null` 이다.
- 구간의 판정 객체 수가 하나라도 다르면 구간을 맞대지 않고 판정의 합계만 보인다(`note_layout_differs`). 한쪽이 도달하지 못한 구간부터는 차이가 `null` 이고 합계에서 뺀다.
- 판정 습관의 오프셋 방향은 서버가 정한다. 모델이 다르게 써도 서버의 값으로 바꾼다.
- 기록이 모자라면 부르지 않고 422 `AI_NOT_ENOUGH_DATA` 다. 보고서와 게이지는 5판, 판정 습관은 10판이다. 화면은 `GET` 의 `notice.need` 를 본다.
- 요약이 커서 읽지 않은 판은 `plays.stale` 에 더한다(12절).

계산하는 동안 프로세스의 메모리다. macOS 의 디버그 빌드에서 계정마다 300판을 넣고 `/report`, `/judge-habit`, `/gauge-advice` 를 차례로 불러 `ps` 의 RSS 로 쟀다. 저장된 프로필이 없는 상태에서 시작했다. 요약의 크기는 골든의 판(노트 344개)에 타이밍 분포를 덧붙여 맞췄다.

| 요약의 글자 | 한 계정 | 세 계정이 함께 |
| --- | ---: | ---: |
| 30 KB | 100 → 161 MiB | 100 → 252 MiB |
| 44 KB | 100 → 165 MiB | 100 → 282 MiB |
| 81 KB | 101 → 184 MiB | 101 → 301 MiB |

골든의 정의는 `tools/compare/src/apps/rbms/ai-play-golden.ts`, 시험은 `src/rbms/ai/play/tests.rs` 다. 판과 프로필은 분석의 골든 파일에 있는 것을 번호로 가리킨다. 주소의 비교 항목은 `cases/ai-play.ts`, 자료는 `ai-play-seed.sql`(원본)과 `ai-play-hub-seed.sql` 이다. play 와 ai 의 시드 뒤에 넣는다.

약점, 태그의 타이밍, 급락한 자리, 옛 버전과 실패한 판, 라이벌의 공유를 켰다 끄는 순서는 `cases/ai-play-rich.ts` 에서 견준다. 자료는 `ai-play-rich-seed.ts` 가 분석의 골든에 있는 판으로 묶음을 시작할 때 만들어 `.cache/seeds` 에 쓴다. 약점 프로필은 최근 90일만 보므로 판의 시각을 고정하지 않고 실행한 시각에서 거꾸로 센다. 원본의 답이 비면 양쪽이 같아도 뜻이 없다. 비면 안 되는 항목은 `requireFrom` 으로 감싼다. 비어 있으면 비교가 멈춘다.

비교 도구의 원본은 언어를 요청에서 읽지 않으므로 언어는 서버 시험으로만 본다.
