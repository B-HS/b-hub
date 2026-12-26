# 앱을 hub 안에 두는 규칙

작성: 2026-12-26. luck, lazy, iidx, trip, rbms 다섯 앱이 hub 하나에서 돈다. 한 앱의 문제가 다른 앱과 hub 에 번지지 않게 하는 규칙과, 앱을 만들 때 고치는 파일을 적는다. 지금은 다섯 앱 모두 자리만 있고 주소가 없다. 로그인은 정하지 않은 것이 있어 자리를 만들지 않았다.

## 1. 고치는 파일

앱을 만드는 사람은 자기 폴더와 표 파일만 고친다.

| 자리 | 내용 |
| --- | --- |
| `src/<앱>/mod.rs` | 앱의 구조체. `new` 가 `Services` 와 설정을 받는다. 필드를 처음 쓸 때 그 필드 위의 `allow(dead_code)` 를 지운다 |
| `src/<앱>/config.rs` | 설정. `crate::config` 의 `optional`, `required`, `provider` 로 읽는다. luck 은 설정이 없다 |
| `src/<앱>/error.rs` | `answer`. hub 가 찾은 실패를 앱의 코드와 문구로 바꾼다. luck 은 hub 의 것을 그대로 쓴다 |
| `src/routes/<앱>/mod.rs` | 주소. `/api/<앱>` 아래에 붙는다. 없는 주소와 틀린 메서드에 앱의 모양으로 답한다 |
| `src/routes/<앱>/mod.rs` 의 `IS_COMPLETE` | 주소를 모두 만들었는지. `false` 면 스위치를 켤 수 없다(4절) |
| `src/routes/<앱>/mod.rs` 의 `JOBS` | 정기 작업. `deploy/crontab` 에 시각도 적는다. 규칙은 `jobs.md` 에 있다 |
| `database/migrations/..._<앱>_create.sql` | 앱의 표. 규칙은 `database.md` 에 있다 |
| `tools/compare/src/endpoints/<앱>.ts` | 앱의 주소와 권한, 남의 것을 부르는 요청. 적지 않으면 `bun run api` 가 실패한다(8절) |

- 핸들러는 `State<Rbms>` 처럼 자기 구조체를 받는다. `State<MySqlPool>` 은 hub 의 풀이므로 쓰지 않는다.
- 핸들러는 `crate::error::Result` 와 hub 의 추출기(`ValidJson`, `ValidQuery`, `Id`)를 그대로 써도 된다. 거기서 나온 `AppError` 는 `isolate` 가 앱의 `answer` 로 바꿔 답한다. 그래서 앱의 코드와 문구로 나가고 `fields` 는 빠진다. 앱에만 있는 실패는 앱의 오류 형식으로 만든다. axum 의 추출기를 바로 쓰면(`Path`, `Json`) 거절이 평문이라 바뀌지 않는다.
- `Services` 에는 앱의 접속 풀, `Background`, `Outbound`, `Logs` 가 있다. 다른 것이 필요하면 `src/services.rs` 에 더한다. 여러 앱이 함께 고치는 파일이므로 한 사람이 모아서 한다.
- 설정은 모두 선택으로 둔다. 값이 없으면 그 기능만 503 `SERVICE_NOT_CONFIGURED` 를 준다. 형식이 틀리면 `from_env` 가 오류를 돌려주고, hub 는 이름만 기록한 뒤 그 앱만 503 으로 두고 시작한다. 새 값은 `.env.example` 에도 적고, 시험 서버에서 비워야 하는 값인지 함께 적는다.
- hub 의 CORS, 출처 확인, 세션 쿠키로 정하는 캐시 규칙은 앱에 적용되지 않는다. 출처 확인은 앱의 라우터가 한다. 앱의 답은 따로 정하지 않으면 모두 `private, no-store` 다.
- hub 사용자의 id 가 아닌 것을 `Actor` 에 넣지 않는다.
- `tools/compare/src/rust-routes.ts` 는 문자열로 적은 `.route`, `.nest`, `.merge` 만 읽는다. 라우터를 함수로 감싸지 않는다.

## 2. 의존

앱은 다른 앱과 hub 의 도메인 모듈을 쓰지 않는다. 함께 쓸 것은 공용 모듈로 올리고 `src/domain.rs` 시험의 `SHARED` 에 이름을 더한다. 앱의 SQL 은 `<앱>_` 로 시작하는 표만 읽고 쓰고, 외래 키도 그 안에서만 만든다. hub 의 사용자 `user` 만 예외다. 읽고 외래 키로 가리킬 수 있지만 고치지 않는다. hub 의 코드도 앱의 모듈을 쓰지 않는다. 앱을 모으는 곳은 `lib.rs`, `config.rs`, `state.rs`, `routes/mod.rs` 넷이다.

`cargo test domain` 이 파일을 글자로 읽어 확인한다. `FROM`, `JOIN`, `INTO`, `UPDATE`, `TABLE` 바로 뒤의 표와, 다른 앱의 접두사로 시작하는 표 이름을 찾는다. `user` 는 바꾸는 문장(`INTO`, `UPDATE`, `DELETE`, `TABLE`, `SET user.`)에서만 잡고, 시험 코드는 넘긴다. 이름을 조각내 만든 SQL 과 `FROM a, user` 처럼 쉼표 뒤에 온 hub 의 표는 찾지 못한다.

## 3. 이름과 기록

`Domain`(`src/domain.rs`) 하나로 기록, 스위치, 무거운 일의 이름을 정한다. `/api` 바로 아래에 주소를 더하면 `Domain::of_api` 에도 적는다. 적지 않으면 시험이 실패한다.

| 곳 | 남는 것 |
| --- | --- |
| 서버 로그 | 요청 안의 모든 줄에 `service`, `method`, `path`, `request_id`. 토큰이 든 경로는 가린다 |
| `log_events` | `service` 와 `correlation_id`. 응답의 `x-correlation-id` 와 같은 값이다 |
| `api_request_log` | `service` |
| Sentry | 태그 `service`, `request_id`. 머리글, 쿠키, 쿼리는 보내지 않는다 |

- `Background` 의 일에는 이름을 준다. 그 일의 로그에도 시작한 요청의 번호가 남는다.
- 스트림으로 보내는 답은 머리글을 보낸 뒤의 로그에 요청 번호가 없다. 그때 난 패닉도 잡지 못하고 연결이 끊긴다.
- 상태 확인처럼 늘 오는 요청은 `api_request_log` 에 남기지 않는다. 목록은 `src/middleware/request_log.rs` 의 `is_recorded` 다.
- Discord 알림은 1분에 20개이고 서비스 하나는 5개까지다.

## 4. 스위치

```bash
/hub domain                      # 지금 상태
/hub domain rbms read_only       # on, read_only, off
```

| 상태 | 동작 |
| --- | --- |
| `on` | 보통. `domain_switch` 에 행이 없어도 이것이다 |
| `read_only` | GET 과 HEAD 만 받는다. 세션 연장처럼 GET 이 쓰는 것은 막지 않으므로 자료를 옮길 때는 `off` 를 쓴다 |
| `off` | 모두 503 |

- 다섯 앱은 처음에 모두 `off` 다. 주소가 덜 만들어진 앱이 404 를 주면 배포된 게임이 기록을 거절된 것으로 저장하기 때문이다.
- 같은 이유로 `IS_COMPLETE` 가 `false` 인 앱은 DB 의 값과 관계없이 503 이고, 명령으로도 켤 수 없다. 스위치는 DB 에 남으므로 켠 뒤에 주소가 없는 옛 이미지로 되돌려도 404 가 나가지 않는다. 앱의 브랜치에서 주소를 만들기 시작할 때 `true` 로 바꾼다. 주소가 빠진 채로 합칠 때는 `false` 로 되돌린다. `cargo test` 는 이 값을 보지 않는다.
- 답은 늘 503 이고 앱의 오류 모양과 `Retry-After: 60` 이다. `log_events` 와 Discord 에는 남기지 않는다.
- 서버는 5초마다 한 번까지만 읽으므로 바꾼 뒤 5초 안에 적용된다. DB 를 읽지 못하면 마지막에 읽은 상태를 쓴다. 시작한 뒤 한 번도 읽지 못했으면 503 이다.
- DB 가 문제일 때는 환경변수 `HUB_DOMAINS_OFF=rbms,trip` 으로 끈다. DB 의 값보다 우선하고 서버를 다시 시작해야 적용된다.
- hub 의 도메인은 끌 수 없다. 관리 API 는 아직 없다. 새 권한을 더하면 `get-session` 의 답이 바뀌므로 관리 화면과 함께 만든다.

## 5. 무거운 일

1ms 를 넘을 수 있는 계산은 `heavy::run(Domain::Rbms, Lane::Shared, || ...)` 로 한다. 그림과 다른 계산이 서로 막지 않도록 그림을 그리는 차례(`src/painter.rs`)와는 따로 센다.

| 줄 | 동시에 |
| --- | --- |
| `Shared` | CPU 수(적어도 2). 한 앱은 그보다 하나 적게 |
| `Large` | 하나. `Shared` 의 자리도 하나 쓴다 |
| `Password` | 둘. 한 앱은 하나. 다른 줄과 따로 센다 |

3초 안에 차례가 오지 않으면 `Busy` 이고 `AppError` 로 바꾸면 503 과 `Retry-After: 3` 이다. DB 접속을 잡은 채 부르지 않는다.

## 6. 외부 요청과 끝내기

- `Outbound` 의 요청은 답의 끝까지 10초다. 다르면 `.timeout(...)` 을 붙인다. 파일이나 스트림처럼 길이를 모르는 것은 `request_patiently` 를 쓴다. 5분 동안 아무것도 오지 않을 때만 끊는다.
- 서버를 끝낼 때 요청을 30초, 뒤에서 도는 일을 합쳐 45초까지 기다린다. 남은 일의 이름을 로그에 적고 끝난다. 이보다 긴 일은 끊겨도 이어 할 수 있게 만든다.

## 7. 상태 확인

| 주소 | 답 |
| --- | --- |
| `GET /api/health` | 늘 200 `ok`. 서버가 요청을 받는지만 본다 |
| `GET /api/health/ready` | DB 를 2초 안에 읽고 빠진 마이그레이션이 없으면 200, 아니면 503. 로그 조회 권한이 있는 사람이 관리 화면의 출처에서 부르면 접속 풀, 앱의 상태, 도는 일이 `details` 에 있다 |

## 8. 시험

`src/testing.rs` 의 `TestServer` 가 시험마다 DB 와 서버를 따로 띄운다. 앱은 꺼진 채로 시작하므로 `server.switch("rbms", "on")` 을 먼저 부른다. 시험에서는 스위치를 저장해 두지 않고 요청마다 읽는다.

- 앱의 설정을 넣으려면 `TestServer::start_configured(이름, |config| ...)` 로 띄운다.
- 방식, hub 로그인, 머리글, 본문을 함께 보내려면 `request_with` 를 쓴다. 앱의 로그인은 머리글에 넣고 `Actor::Nobody` 를 준다.
- `Answer` 의 `bytes` 는 받은 그대로이고 `body` 는 JSON 이다. JSON 이 아니거나 비었으면(204) `body` 가 null 이다.

`tools/compare` 의 `bun run api` 는 다섯 앱을 켜고 시작한다. `src/endpoints/<앱>.ts` 의 항목마다 여섯 역할의 답, 다른 사이트에서 온 쓰기, 남의 것을 부르는 요청을 시험한다. hub 의 쿠키를 쓰지 않거나 자기 사이트의 Origin 만 받는 앱은 항목의 `visitors` 에 사이트의 주소(`origin`), 역할마다의 로그인 머리글(`createHeaders`), 세션을 넣는 함수(`restoreSessions`)를 준다. 쿠키가 아닌 머리글로 로그인하면 다른 사이트의 쓰기는 시험하지 않는다.
