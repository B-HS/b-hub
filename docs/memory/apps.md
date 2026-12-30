# 앱을 hub 안에 두는 규칙

작성: 2026-12-26. luck, lazy, iidx, trip, rbms 다섯 앱이 hub 하나에서 돈다. 한 앱의 문제가 다른 앱과 hub 에 번지지 않게 하는 규칙과, 앱을 만들 때 고치는 파일을 적는다. 다섯 앱의 주소는 모두 있고, 켜고 끄는 것은 스위치(4절)가 정한다. 로그인은 9절에 있다.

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
| `Password` | 둘. 다른 줄과 따로 센다. **게임의 로그인과 가입만 쓴다** |
| `Page` | 모든 앱을 합쳐 하나. `Password` 의 자리도 하나 쓴다. 웹에서 온 비밀번호는 로그인, 가입, 잇기, 바꾸기 모두 여기서 계산한다. 웹의 요청이 몰려도 게임이 로그인할 자리가 남는다 |

3초 안에 차례가 오지 않으면 `Busy` 이고 `AppError` 로 바꾸면 503 과 `Retry-After: 3` 이다. DB 접속을 잡은 채 부르지 않는다.

### 본문의 자리

핸들러는 본문을 통째로 메모리에 읽는다. 큰 본문이 한꺼번에 몰리면 메모리가 모자라므로 `hold_body`(`src/middleware/body_room.rs`)가 자리가 있을 때만 들여보낸다. 로그인과 권한을 보기 전이고, 자리는 답을 만들면 돌려준다.

| 것 | 값 |
| --- | --- |
| 모두 합해 | 48 MiB |
| 방문자의 주소 하나 | 32 MiB. 한 사람이 자리를 모두 차지하지 못한다 |
| 자리를 쓰지 않는 본문 | 64 KiB 까지 |
| 세는 크기 | 파일 양식은 길이의 2배, 나머지는 8배. 주소 하나의 몫까지만 센다. JSON 은 읽고 나면 글자보다 몇 배 커진다 |
| 길이를 알리지 않은 본문 | 32 MiB 로 센다 |

- 30초 안에 자리가 나지 않으면 503 과 `Retry-After: 3` 이다. 앱의 주소는 앱의 문구로 답한다. 기다리는 동안에는 본문을 읽지 않으므로 메모리를 거의 쓰지 않는다. 느린 회선에서 파일 여럿을 함께 올리면 차례로 들어오므로 `heavy` 보다 오래 기다린다.
- 저장소의 파일을 메모리로 읽는 `Storage::read` 도 모두 합해 32 MiB 까지다. 가장 큰 파일은 한 번에 하나만 읽는다. 내용을 다 쓸 때까지 자리를 잡고, 10초 안에 자리가 나지 않으면 503 이다. 읽는 대로 내보내면 되는 파일은 `Storage::open` 을 쓴다. 자리를 잡지 않는다.
- 다른 서버에서 받는 큰 파일도 같은 자리를 쓴다. 받기 전에 `Storage::room_for` 로 자리를 얻고, 받은 내용을 `hold` 로 넣으면 남는 자리는 돌려준다. 메일 서버에서 처음 받는 첨부가 이렇게 한다. 받는 동안에는 파일의 네 배까지 메모리를 쓰므로 자리 없이 여럿을 함께 받지 않는다.
- AI 대화의 그림은 메모리에 모으지 않는다. 저장소에서 오는 대로 base64 로 바꿔 공급자에게 보낸다(`src/ai/provider.rs` 의 `with_body`). 자리도 잡지 않는다.
- 드라이브의 파일과 블로그의 그림(`/upload`, `/upload-blog-image`)은 10GB 까지라 메모리에 두지 않는다. 디스크의 자리를 쓴다(`uploads.md`).
- rbms 는 자기 자리(`src/rbms/room.rs`)를 쓰고 luck 은 본문을 받지 않아 붙이지 않았다. **본문을 받는 앱을 더하면 `src/routes/mod.rs` 에서 라우터에 붙인다.**

## 6. 외부 요청과 끝내기

- `Outbound` 의 요청은 답의 끝까지 10초다. 다르면 `.timeout(...)` 을 붙인다. 파일이나 스트림처럼 길이를 모르는 것은 `request_patiently` 를 쓴다. 5분 동안 아무것도 오지 않을 때만 끊는다. HTTP/2 에서는 한 서버의 답들이 연결 하나를 함께 쓴다. 열어 두고 읽지 않은 답이 다른 답을 막지 않도록 읽기 전에 받는 양을 답마다 256 KiB, 연결마다 16 MiB 로 둔다.
- 서버를 끝낼 때 요청을 30초, 뒤에서 도는 일을 합쳐 45초까지 기다린다. 남은 일의 이름을 로그에 적고 끝난다. 이보다 긴 일은 끊겨도 이어 할 수 있게 만든다.

## 7. 상태 확인

| 주소 | 답 |
| --- | --- |
| `GET /api/health` | 늘 200 `ok`. 서버가 요청을 받는지만 본다 |
| `GET /api/health/ready` | DB 를 2초 안에 읽고 빠진 마이그레이션이 없으면 200, 아니면 503. 로그 조회 권한이 있는 사람이 관리 화면의 출처에서 부르면 접속 풀, 앱의 상태, 도는 일이 `details` 에 있다 |

## 8. 시험

`src/testing.rs` 의 `TestServer` 가 시험마다 서버를 띄우고 DB 하나를 빌려준다. 표를 만드는 데 시험보다 오래 걸려서, `stop` 이 DB 를 비워 다음 시험에 넘긴다. 행을 모두 지우고, 마이그레이션이 넣은 행과 자동 번호를 처음으로 되돌리고, 남은 접속을 끊는다. 시험이 표를 바꿨으면 그 DB 는 버린다. 실패한 시험의 DB 는 남고 이름은 시험의 출력에 있다. 앱은 꺼진 채로 시작하므로 `server.switch("rbms", "on")` 을 먼저 부른다. 시험에서는 스위치를 저장해 두지 않고 요청마다 읽는다.

- 앱의 설정을 넣으려면 `TestServer::start_configured(이름, |config| ...)` 로 띄운다.
- 방식, hub 로그인, 머리글, 본문을 함께 보내려면 `request_with` 를 쓴다. 앱의 로그인은 머리글에 넣고 `Actor::Nobody` 를 준다.
- `Answer` 의 `bytes` 는 받은 그대로이고 `body` 는 JSON 이다. JSON 이 아니거나 비었으면(204) `body` 가 null 이다.

`tools/compare` 의 `bun run api` 는 다섯 앱을 켜고 시작한다. `src/endpoints/<앱>.ts` 의 항목마다 여섯 역할의 답, 다른 사이트에서 온 쓰기, 남의 것을 부르는 요청을 시험한다. hub 의 쿠키를 쓰지 않거나 자기 사이트의 Origin 만 받는 앱은 항목의 `visitors` 에 사이트의 주소(`origin`), 역할마다의 로그인 머리글(`createHeaders`), 세션을 넣는 함수(`restoreSessions`)를 준다. 쿠키가 아닌 머리글로 로그인하면 다른 사이트의 쓰기는 시험하지 않는다.

## 9. 로그인

GitHub 와 Google 로그인은 hub 하나로 한다. 앱은 제공자를 따로 두지 않는다. rbms 와 iidx 는 앱의 계정이 있어 그 비밀번호로도 웹에 들어온다. 앱의 프로필과 계정은 앱이 만든다.

| 들어온 길 | `SignedIn` | `site_session` 의 행 | 관리자 |
| --- | --- | --- | --- |
| hub 의 GitHub 나 Google | `Hub(Visitor)` | `user_id`, `hub_session_id` | hub 의 역할대로 |
| 앱의 비밀번호 | `Account(AccountSession)` | `account_id` | 될 수 없다. 이은 hub 사용자가 관리자여도 같다 |

| 사이트 | 방문자를 알아보는 것 | 로그인하는 길 |
| --- | --- | --- |
| trip | hub 의 쿠키(`Domain=.gumyo.net`) | `/api/auth/start` → hub 의 `/api/auth/sso/trip` → 돌아갈 화면 |
| iidx, rbms | `__Host-<앱>.session`. 표는 `site_session` | `/api/auth/start` → hub 의 `/api/auth/sso/<앱>` → `/api/auth/callback` |
| lazy | 앱이 만드는 JWT | `Auth::depart` 와 `Auth::arrive` 를 자기 주소에서 부른다 |

### 앱이 할 일

1. 자기 구조체에 `SiteApp`(`src/site.rs`)을 구현한다. `welcome` 은 hub 로 들어온 사람에게 먼저 보여 줄 화면이 있으면 그 경로를 돌려준다. 가려던 곳은 콜백이 `next` 로 붙이고, 언어도 그 화면의 것을 따른다(`/connect?next=%2Fimport`, `/en/connect?next=%2Fen%2Fimport`). `show` 는 `get-session` 의 `user` 다. `None` 이면 비로그인으로 답한다. 역할은 `SignedIn::role_for` 로 정한다.
2. 자기 라우터에 핸들러를 더한다. trip 은 `callback` 을 넣지 않는다. hub 의 `/api/auth/*` 를 통째로 넘기지 않는다.

    ```rust
    .route("/auth/start", get(site_auth::start::<Iidx>))
    .route("/auth/callback", get(site_auth::callback::<Iidx>))
    .route("/auth/get-session", get(site_auth::show_session::<Iidx>))
    .route("/auth/sign-out", post(site_auth::sign_out::<Iidx>))
    ```

3. 핸들러는 `SiteVisitor<Iidx>` 로 방문자를 받는다. 쓰기 요청이면 Origin 을 먼저 보고, 관리자가 남으로 둘러보는 중이면 거절한다. 거절의 문구는 `SiteApp::refuse` 로 바꾼다.
4. Origin 이 없는 쓰기를 받아야 하면(trip 의 Server Action) `ALLOWS_MISSING_ORIGIN` 을 켠다. 그 가운데 Origin 이 꼭 있어야 하는 주소(trip 의 올리기)는 `SiteAddress::is_origin_of(headers, false)` 로 한 번 더 본다. 추출기를 쓰지 않는 주소(비밀번호 로그인)도 이 함수로 직접 본다.
5. 앱의 계정이 있으면 `AccountApp::account_of` 도 구현하고 핸들러는 `SiteAccount<Rbms>` 로 계정을 받는다. hub 로 들어왔으면 `user_id` 로, 비밀번호로 들어왔으면 계정의 id 로 찾는다. **이은 hub 사용자가 정지됐으면 `None` 을 돌려준다.** 앱마다 세션 표를 만들지 않는다. 자기 표를 두면 공용 핸들러가 그 쿠키를 지운다.
    - `SiteVisitor` 는 비밀번호로 들어온 사람에게 비어 있다. 계정 잇기와 관리자 주소처럼 hub 의 사용자가 필요한 곳에 쓴다.
    - 비밀번호가 맞으면 `SiteSessions::create_for_account` 가 쿠키를 돌려준다. 그 브라우저에 있던 앞의 로그인은 hub 의 것까지 끝낸다. 부르기 전에 Origin 을 직접 본다.
    - 비밀번호를 바꾸거나 계정을 지우거나 관리자가 계정을 옮기는 트랜잭션에서 `end_all_of_account` 를 부른다. DB 는 계정이 지워진 것을 모른다. 지금 세션을 남기려면 `SiteAddress::session_hash` 를 넘긴다.
6. 프로그램이 부르는 관리 주소는 `AdminToken`(`src/rbms/extract.rs`)으로 hub 의 API 토큰과 역할을 확인한다. 앱의 토큰은 다른 표에 있어 통하지 않는다.
7. 사용자를 지우기 전에 할 일이 있으면 `UserCleanup::clean_up`(`src/user_cleanup.rs`)을 채운다. 같은 트랜잭션에서 돌고, 파일을 지우는 일처럼 커밋한 뒤에 할 것은 함수로 돌려준다. 새 앱은 `state.rs` 의 목록에 더한다.
8. 앱이 토큰을 내주면 `src/revoke_access.rs` 의 목록에 지우는 문장을 더한다. 계정이 있는 앱은 이은 계정의 비밀번호 세션을 끊는 문장과 비밀번호를 비우는 문장도 더한다. 비밀번호 세션의 행에는 `user_id` 가 없으므로 계정과 이어서 지운다.

    ```sql
    DELETE site_session FROM site_session JOIN iidx_account ON iidx_account.id = site_session.account_id
    WHERE site_session.site = 'iidx' AND iidx_account.user_id = ?
    ```

9. 비밀번호는 `src/password.rs` 로 확인한다. 웹에서 온 것은 `heavy::run` 의 `Page` 줄, 게임에서 온 것은 `Password` 줄에서 돌린다. 틀린 것만 세는 한도는 계산하기 전에 `RateLimiter::count` 로 세고 맞으면 `give_back` 으로 돌려준다.
10. 주소가 다른 앱(lazy)도 `Auth::depart` 에 요청의 머리글을 그대로 넘긴다. 다른 사이트가 연 시작을 거기서 거른다.

### 계정을 바꾸는 화면

화면을 연 뒤 다른 탭에서 다른 사람으로 로그인하면, 남의 계정을 잇거나 끊을 수 있다. 계정을 고르기 전에는 견줄 계정의 id 도 없다. 그래서 `GET /api/iidx/account` 와 `GET /api/rbms/fe/account` 의 `hub` 에 사람마다 다른 표시 `mark`(32자)가 있다. 화면은 계정을 만들거나 잇거나 끊거나 비밀번호를 바꿀 때 이것을 `X-Hub-Viewer` 로 되돌려 보낸다. 지금 로그인한 사람의 것과 다르면 409 `VIEWER_CHANGED` 이고 아무것도 바뀌지 않는다. 보내지 않으면 견주지 않는다. 표시는 사이트와 hub 사용자의 id 에서 나온 해시라 id 를 알려 주지 않고, 로그인을 다시 해도 같다(`Visitor::mark`).

### 지키는 것

- **코드.** 32바이트, 60초, 한 번이다. DB 에는 해시만 있다(`verification` 의 `sso:`). 다른 것을 확인하기 전에 먼저 지운다. 시작한 브라우저의 쿠키, 사이트, `challenge` 가 모두 맞아야 통과한다.
- **코드를 만드는 근거는 `__Host-hub.session` 하나다.** hub 의 호스트에만 있는 쿠키다. 그래서 다른 사이트에서 이미 로그인한 사람도 처음 한 번은 제공자를 거친다.
- **시작은 사이트의 화면이나 주소창에서만 한다.** `Sec-Fetch-Site` 가 `cross-site` 나 `same-site` 면 첫 화면으로 보낸다. 머리글이 없으면 시작한다.
- **돌아갈 주소는 `<앱>_PUBLIC_URL` 로만 만든다.** 요청에서는 경로(`next`)만 받고 시작할 때와 돌아올 때 다시 확인한다. 한글과 문장 부호도 받는다. 인코딩한 길이가 1000자를 넘으면 첫 화면으로 간다. `next` 에 든 앞의 `error` 는 뺀다. Host 머리글은 보지 않는다.
- **제공자에게는 누구인지만 묻는다.** 받은 토큰은 저장하지 않는다. 메일과 드라이브가 쓰는 넓은 권한의 토큰을 덮지 않게 하기 위해서다.
- **hub 로 들어온 사이트의 세션은 hub 의 세션에 매달린다.** 어디에서 로그아웃하거나 정지되면 그 브라우저의 모든 사이트가 끝난다. 비밀번호로 들어온 세션은 그 사이트에서만 끝난다. 사이트에서 하루에 한 번 늘릴 때 hub 의 세션도 함께 늘린다. `get-session` 만 늘리고 `disableRefresh=true` 면 늘리지 않는다.
- **브라우저 하나에 hub 의 세션은 하나다.** hub 의 쿠키가 있는 브라우저에서 다시 로그인하면 같은 사용자의 앞 세션에 딸린 사이트가 새 세션으로 옮겨 가고 앞 세션은 끝난다. 사이트로 가며 다른 사용자로 로그인하면 `__Host-hub.session` 의 앞 세션과 딸린 사이트가 끝난다.
- 관리자가 남으로 둘러보다 trip 이나 hub 에서 로그아웃하면 본인의 세션도 끝난다.
- `fresh=1` 로 시작하면 로그인돼 있어도 제공자를 다시 거친다. 최근에 로그인했는지는 `Visitor::signed_in_at` 으로 본다.
- 끝난 세션은 매일의 정리에서 `site_session::delete_expired` 로 지운다. 비밀번호 세션은 따라 지워질 것이 없어 꼭 필요하다.
- 실패하면 화면의 주소에 `error` 가 붙는다. trip 과 rbms 는 `/login` 이고 가려던 경로도 `next` 로 붙는다(`/login?next=%2Ftrips&error=...`). 첫 화면이었으면 붙지 않는다. iidx 는 시작할 때 준 화면이다.
- 로그인 화면의 언어는 `next` 를 따른다. `next` 가 `/en` 이나 `/ja` 로 시작하면 `/en/login`, `/ja/login` 이고 나머지는 `/login` 이다. 시작할 때 준 쿠키가 없으면 `next` 도 언어도 모르므로 `/login` 이다.
- hub 의 `/api/auth/sso/<앱>` 은 브라우저가 여는 주소라 JSON 으로 답하지 않는다. 한도를 넘거나 DB 를 쓰지 못해도 사이트로 돌려보낸다. 없는 사이트의 이름과, 주소가 설정되지 않은 사이트만 JSON 이다.

| `error` | 뜻 |
| --- | --- |
| `state_mismatch` | 시작한 브라우저가 아니거나 10분이 지났거나 쿠키를 받지 않는다. 제공자에서 돌아오는 주소를 두 번 연 때도 같다. 이미 로그인돼 있으면 iidx 와 rbms 는 첫 화면으로 간다 |
| `invalid_code` | 이미 썼거나 60초가 지났거나 다른 사이트의 코드다 |
| `cookies_blocked` | 제공자를 거쳤는데 hub 의 쿠키가 남지 않았다 |
| `session_ended` | 그사이 로그아웃했거나 정지됐다 |
| `provider_not_found`, `invalid_request` | 시작한 주소가 틀렸다 |
| `impersonating` | 관리자가 남으로 둘러보는 세션이다 |
| `too_many_requests` | 로그인을 너무 자주 시작했다. 주소마다 10초에 10번이다 |
| `internal_error` | hub 가 DB 를 쓰지 못했다. 잠시 뒤 다시 하면 된다 |
| `account_not_linked`, `BANNED_USER`, `access_denied` 등 | hub 의 로그인이 준 것 그대로 |

### 계정을 빼앗겼을 때

```bash
/hub revoke-access <hub 사용자 id>
```

모든 브라우저의 hub 와 hub 로 들어온 사이트의 로그인, hub 의 API 토큰을 한 번에 끊는다. 캘린더 앱의 주소는 새것으로 바뀌므로 쓰던 앱에 다시 등록한다. 앱의 계정과 토큰은 앱이 만들어질 때 목록에 더한다. 로그인 수단은 지우지 않으므로 GitHub 와 Google 의 계정을 먼저 되찾는다.
