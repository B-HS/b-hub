# iidx

작성: 2026-12-26. 단일 앱의 iidx-rank 서버를 옮긴 것이다. 원본의 서버 주소가 모두 있고 화면은 아직 옮기지 않았다.

## 표

`20261227002000_iidx_create` 가 14개를 만든다. 계정은 `iidx_account` 이고 id 는 원본의 UUID 그대로다. 다른 표는 모두 이것을 가리키며 그 열의 이름은 `account_id`, `author_id`, `owner_id` 등이다. `iidx_account.user_id` 는 이은 hub 사용자이고 비어 있을 수 있다. hub 사용자를 지우면 DB 는 이 열만 비운다. 나머지는 아래의 "hub 사용자를 지울 때" 를 본다.

## 계정과 로그인

계정은 이메일과 비밀번호로 들어오거나, hub 의 GitHub 나 Google 로 들어온 사람이 잇거나 만든다. 공용 규칙은 `apps.md` 9절에 있다.

| 들어온 길 | 화면과 확장에 보이는 것 | 관리자 |
| --- | --- | --- |
| 비밀번호 | 그 계정 | 될 수 없다. 이은 hub 사용자가 관리자여도 같다 |
| hub, 이은 계정이 있다 | 이은 계정. 이메일만 hub 의 것 | hub 의 역할대로 |
| hub, 이은 계정이 없다 | 비로그인. `/connect` 에서 고른다 | |

**화면과 확장에 나가는 사용자 id 는 늘 `iidx_account.id` 다.** hub 사용자의 id 를 내보내지 않는다. 확장과 브라우저가 이 id 를 저장해 둔다.

### better-auth 와 같은 주소

화면이 better-auth 의 클라이언트를 계속 쓴다. 주소, 오류 코드, 오류의 모양(`{ message, code }`, 봉투 없음)을 바꾸지 않는다. `src/routes/iidx/auth.rs` 와 `src/iidx/sign_in.rs` 에 있다.

| 주소 | 답 |
| --- | --- |
| `POST /api/iidx/auth/sign-in/email` | `{ redirect: false, user }` 와 쿠키 |
| `POST /api/iidx/auth/sign-up/email` | `{ user }` 와 쿠키. 계정과 프로필을 한 트랜잭션으로 만든다 |
| `GET /api/iidx/auth/get-session` | `{ session: { expiresAt }, user }` 나 `null` |
| `POST /api/iidx/auth/sign-out` | `{ success: true }` |
| `GET /api/iidx/auth/start`, `/callback` | hub 로 들어오는 길. `apps.md` 9절 |

원본과 일부러 다르게 한 것

- 답과 세션에 토큰이 없다. 스크립트가 볼 까닭이 없다.
- 쓰기 요청의 Origin 은 사이트의 주소와 같아야 한다. 원본은 쿠키도 Origin 도 없으면 통과시켰다. 본문보다 먼저 본다.
- 본문은 JSON 만 받는다. 원본은 양식도 받았다.
- 이름과 이메일은 255자까지다. 넘으면 400 `VALIDATION_ERROR` 다. 본문은 16KiB 까지다.
- `image` 는 저장하지 않고 늘 `null` 이다. `callbackURL` 과 `rememberMe` 는 형식만 보고 쓰지 않는다.
- `emailVerified` 는 비밀번호로 들어오면 늘 `false` 다.
- 있는 주소에 틀린 메서드를 쓰면 404 대신 405 다.
- 이은 hub 사용자가 정지됐으면 비밀번호가 맞아도 403 `BANNED_USER` 다.

### 계정의 주소

봉투를 쓴다. 쓰기는 GitHub 나 Google 로 들어온 세션만 할 수 있다. 비밀번호로 들어왔으면 403 `HUB_SESSION_REQUIRED` 다. 바꾸는 주소는 모두 `GET /account` 와 같은 모양으로 바뀐 뒤의 상태를 준다.

| 주소 | 하는 일 | 실패 |
| --- | --- | --- |
| `GET /api/iidx/account` | `{ hub: { name, email, mark } \| null, account: { handle, email, hasPassword, linkedAt, isEmpty } \| null }`. hub 의 이메일은 가린다 | 401 `AUTH_REQUIRED` |
| `POST /api/iidx/account` `{ name }` | 새 계정을 만들어 잇는다 | 409 `ACCOUNT_LINKED` |
| `POST /api/iidx/account/link` `{ email, password }` | 옛 계정을 잇는다 | 401 `INVALID_EMAIL_OR_PASSWORD`, 409 `ACCOUNT_LINKED`, 403 `BANNED_USER` |
| `DELETE /api/iidx/account/link` | 끊는다 | 403 `SESSION_NOT_FRESH`, 409 `PASSWORD_REQUIRED`, 404 `ACCOUNT_REQUIRED` |
| `PUT /api/iidx/account/password` `{ password, revokeOthers }` | 비밀번호를 다시 정한다. `revokeOthers` 는 기본이 `true` 이고 비밀번호 세션을 모두 끊는다 | 403 `SESSION_NOT_FRESH`, 409 `EMAIL_REQUIRED`, 404 `ACCOUNT_REQUIRED` |

- 바꾸는 네 주소는 `X-Hub-Viewer` 가 있으면 지금 로그인한 사람의 `mark` 와 견주고, 다르면 409 `VIEWER_CHANGED` 다(`apps.md` 9절). 끊기와 비밀번호 바꾸기는 `X-Viewer-Id` 도 이 사람의 계정과 견준다. 계정이 없는 사람이 보내도 409 다. 본문, 한도, 로그인한 지 얼마나 됐는지보다 먼저 본다.
- 끊기와 비밀번호 바꾸기는 하루 안에 hub 로 로그인했어야 한다.
- 이메일이 같다는 이유로 잇지 않는다. 아무도 확인한 적이 없는 값이다. 먼저 이은 사람이 갖는다.
- **빈 계정은 잇기가 바꾼다.** 비밀번호가 없고 기록, 이력, 가져오기, 글, 댓글, 파일, 팔로우, 차단이 한 줄도 없으면 빈 것이다(`isEmpty`). 옛 계정을 이으면 빈 새 계정은 지워진다. 계정에 딸리는 표를 더하면 `src/iidx/account/link.rs` 의 `is_empty` 에도 더한다. 잇는 트랜잭션은 두 계정의 행을 잠그는 것으로 시작한다. 그 앞에서 무엇이든 읽으면 잠금을 기다리는 동안 저장된 자료가 보이지 않는다.
- 비밀번호를 바꾸거나 계정을 옮기는 트랜잭션은 계정의 행을 먼저 고친 뒤 세션을 끊는다. 로그인은 세션을 만드는 동안 `Accounts::hold` 로 그 행을 붙잡는다. 순서를 바꾸면 옛 비밀번호로 만든 세션이 남는다.

### 한도

| 세는 것 | 한도 | 넘으면 |
| --- | --- | --- |
| 로그인과 잇기, 비밀번호 바꾸기 | 주소마다 10초 3번 | 429. 로그인은 원본처럼 코드가 없고, 계정의 주소는 `RATE_LIMITED` |
| 가입 | 주소마다 10초 3번. 비밀번호를 계산하는 가입은 하루 10번 | 429, 코드 없음 |
| 세션 조회, 로그아웃 | 주소마다 따로 10초 100번. 방문자의 주소가 없는 요청은 세지 않는다 | 429, 코드 없음 |
| 잇기, 비밀번호 바꾸기 | hub 사용자마다 1분 5번 | 429 `RATE_LIMITED` |
| 틀린 비밀번호 | 계정과 주소의 짝마다 한 시간 20번, 계정 전체 200번 | 429 `TOO_MANY_ATTEMPTS` |

없는 이메일은 앞의 255자로 센다. 그보다 긴 이메일은 저장될 수 없다. IPv6 는 앞의 64비트가 같으면 한 주소다. 틀린 비밀번호는 계산하기 전에 세고 맞으면 돌려준다. 기다릴 초는 로그인에서 본문의 `retryAfter` 와 `X-Retry-After`, 계정의 주소에서 `error.details.retryAfter` 와 `Retry-After` 에 있다.

### 확장이 부르는 주소

`GET /api/iidx/extension/session` 은 `{ user: { id, name, handle } | null }` 이다. 배포된 확장이 부르므로 바꾸지 않는다. 프로필이 없으면 만든다. 옮긴 계정에는 프로필이 없을 수 있다. 읽지 못하면 503 `AUTH_UNAVAILABLE`, 핸들이 겹쳐 프로필을 만들지 못하면 503 `PROFILE_UNAVAILABLE` 이다.

### 핸들러가 받는 것

`src/iidx/extract.rs` 에 있다. 순서는 원본과 같다.

| 추출기 | 확인 |
| --- | --- |
| `IidxViewer`, `Option<IidxViewer>` | 쓰기면 Origin(403 `ORIGIN_NOT_ALLOWED`) → 세션과 계정(401 `AUTH_REQUIRED`) |
| `IidxWriter` | 위에 더해 `X-Viewer-Id` 가 있으면 계정의 id 와 같다(409 `VIEWER_CHANGED`) |
| `Importer` | `IidxWriter` 와 같다. Origin 이 `IIDX_EXTENSION_ORIGINS` 에 있어도 된다. 가져온 길(`Channel`)도 정한다 |
| `IidxAdmin` | `IidxViewer` → 관리자(403 `ADMIN_REQUIRED`) → `X-Viewer-Id` |
| `HubSession` | hub 로 들어온 세션. 계정은 없어도 된다. `X-Hub-Viewer` 가 있으면 견준다 |
| `HubOwner` | 위에 더해 `X-Viewer-Id` 가 있으면 계정의 id 와 같다. 계정을 바꾸는 주소가 쓴다 |
| `IidxJson<T>` | 415 `UNSUPPORTED_MEDIA_TYPE` → 413 `PAYLOAD_TOO_LARGE` → 400 `MALFORMED_JSON` → 400 `INVALID_INPUT` |
| `LargeIidxJson<T>` | 같다. 본문이 커서 무거운 일의 차례에서 읽는다 |

- 게시판만 `INVALID_INPUT` 대신 `VALIDATION_ERROR` 를 준다. 핸들러가 `Result<IidxJson<T>>` 로 받아 `for_board` 로 바꾼다.
- 경로의 값은 `src/routes/iidx/segment.rs` 의 `Segment` 로 받는다. 읽지 못하는 글자는 빈 값이 되어 주소마다 정한 코드로 거절된다.
- 같은 코드에 문구가 여럿이면 `IidxError` 의 항목을 나누고 `serialize` 에 코드를 적는다.
- 본문은 4,096바이트까지다. 더 받는 주소는 자기 라우터에 `DefaultBodyLimit` 을 붙인다.
- 관리자가 남으로 둘러보는 중이면 쓰기는 403 `IMPERSONATING` 이다.
- 누가 로그인했는지 읽지 못하면 503 `AUTH_UNAVAILABLE` 이다.
- 계정의 자료를 쓰는 트랜잭션은 첫 문장으로 `lock_account`(`src/iidx/account/mod.rs`)를 부른다. `false` 면 그사이 계정이 지워진 것이다. 401 `AUTH_REQUIRED` 로 답한다. 잠그지 않고 쓰면 지워진 계정에서 외래 키 오류(1452)가 난다.
- **zod 는 글자 수를 코드 포인트로 센다**(4.6.7 을 실행해 확인했다). 원본의 스키마를 옮길 때는 garde 의 `length(chars, …)` 를 쓴다. 비밀번호의 길이는 better-auth 가 재므로 UTF-16 단위다.

### 본문을 읽는 방법이 원본과 다른 것

화면과 확장은 이렇게 보내지 않는다. 그대로 두었다.

- 같은 키가 겹친 JSON 은 400 이다. 원본은 마지막 값을 쓴다.
- 짝이 없는 서로게이트가 이스케이프로 든 글자는 400 이다. 원본은 받고, 대체 문자로 저장된다.
- 본문 안쪽의 객체 자리(`player`, `notesRadar`, `charts` 의 곡)에 값의 수와 형이 맞는 배열을 넣으면 받을 수 있다. 원본은 400 이다.
- `generatedAt` 이 `0000-02-29` 이면 400 이다. 원본은 저장한다. MySQL 이 0년을 윤년으로 보지 않는다.

이름 하나를 받는 칸(램프, 랭크, 난이도, 글의 종류 등)은 `deserialize_name` 으로 읽는다. serde 는 `{"HARD":null}` 도 그 이름으로 읽기 때문이다.

### hub 사용자를 지울 때

- 비밀번호가 있으면 연결만 풀고 비밀번호 세션을 끊는다. 지우는 사람이 정지된 상태면 비밀번호도 비운다. 비우지 않으면 지운 것이 정지를 푼다.
- 비밀번호가 없으면 다시 들어올 길이 없으므로 계정과 자료를 지운다. 남의 글에 단 댓글은 글의 수에서 먼저 뺀다. 그림은 커밋한 뒤 저장소에서 지우고, 남은 글이 쓰는 것은 남긴다.

### 명령

```bash
/hub iidx-account audit <핸들이나 이메일>            # 자료의 수, 이은 사람, 지울 파일의 수
/hub iidx-account delete <핸들이나 이메일>           # 계정과 자료를 지운다. hub 사용자는 남는다
/hub iidx-account sign-out <핸들이나 이메일>         # 비밀번호로 들어온 로그인만 끊는다
/hub iidx-account link <핸들이나 이메일> <hub id>    # 이은 사람이 없는 계정을 잇는다
/hub iidx-account move <핸들이나 이메일> <hub id>    # 남에게 이어진 계정을 옮긴다
```

- `audit` 말고는 보여 주고 확인을 받는다. `link` 와 `move` 는 비밀번호를 비우고 비밀번호 세션을 끊는다. 본인이 설정에서 새로 정한다.
- 이을 사용자에게 빈 새 계정이 있으면 함께 지운다. 자료가 있으면 거절한다.
- `delete` 는 지우지 못한 파일의 키를 보이고 실패로 끝난다. 그림의 저장소는 `IIDX_R2_URL`, `IIDX_R2_ACCESS_KEY`, `IIDX_R2_SECRET_KEY` 다.
- `/hub revoke-access` 는 이은 계정의 비밀번호를 비우고 비밀번호 세션을 끊는다.

### 시험과 비교

`cargo test iidx` 의 자료는 `src/iidx/seed.sql` 이다. 원본과 견주는 항목은 `tools/compare/src/apps/iidx/cases/sign-in.ts` 이고 `bun run compare --app=iidx sign-in` 으로 돌린다. 기록과 가져오기, 곡 목록 갱신은 `cases/import.ts` 의 `import`, `record-rules`, `catalog-sync` 다. `import` 는 10초 제한을 두 번 기다린다. 프로필과 설정, 파일, 게시판은 `cases/community.ts` 의 `profiles`, `files`, `files-down`, `board`, `board-limits` 다. `hub-seed.sql` 은 `seed.sql` 과 같은 자료를 hub 의 표에 넣는다.

## 기록과 가져오기

`src/iidx/record.rs` 와 `src/iidx/import/` 에 있다. 확장이 넘기는 본문의 규격, 화면과의 메시지, 반영 규칙은 단일 앱의 `docs/memory/sites/iidx-rank-eamusement.md` 가 정한다.

| 주소 | `data` | 실패 |
| --- | --- | --- |
| `GET /api/iidx/records` | `{ userId, records }`. 곡 id 순서 | 500 `INTERNAL_ERROR` |
| `PATCH /api/iidx/records` `{ chartId, lamp, scoreGrade?, memo? }` | 저장된 기록 | 400 `CHART_UNAVAILABLE` |
| `POST /api/iidx/cache/refresh` | `GET /records` 와 같다. 비울 저장이 없어 다시 읽기만 한다 | |
| `POST /api/iidx/import/records` | 가져온 결과. 바뀐 곡은 1,000개, 찾지 못한 곡은 200개까지 보인다 | 400 `UNSUPPORTED_STYLE`, 429 `IMPORT_COOLDOWN` |
| `GET /api/iidx/import/status` | `{ latest }`. 건수는 마지막 가져오기, 플레이어는 DJ NAME 이 있는 마지막 가져오기의 것이다 | 500 `INTERNAL_ERROR` |

- `scoreGrade` 와 `memo` 를 보내지 않으면 지금 값이 남는다. `scoreGrade: null` 은 지운다. `memo: null` 은 400 이다.
- 이력은 램프나 랭크가 바뀔 때만 는다. 그때만 출처가 `manual` 이 된다. 이력을 읽는 주소는 원본에도 없다.
- **바꾼 것이 없는 가져오기는 마지막 것만 남는다.** 가져올 때마다 그 앞의 것을 지운다. DJ NAME 이 있는 마지막 것은 화면의 플레이어가 거기에서 오므로 남긴다.
- **저장과 가져오기는 계정의 행을 잠그고 한 줄로 선다.** 시각도 잠근 뒤에 정한다. 잠그지 않으면 두 요청이 같은 기록을 보고 이력을 겹쳐 쓰고 10초 제한을 함께 지나간다.
- 곡을 찾는 일(`Matches::find`)은 잠그기 전에 무거운 일의 차례에서 한다. 그사이 곡 목록이 갱신되면 앞의 목록으로 찾은 곡에 저장된다. 기록은 남고 목록에만 보이지 않는다.
- 본문은 2MiB 까지다. nginx 의 `client_max_body_size` 도 그 이상이어야 한다.
- 모르는 램프나 랭크가 표에 한 줄이라도 있으면 그 계정의 조회가 500 이다. 원본도 같다.
- 500 의 문구는 hub 의 것이다. 원본은 주소마다 달랐다. 코드는 같고 화면은 코드만 읽는다.
- 홈의 집계는 브라우저가 기록과 곡 목록으로 계산한다. 서버에 주소가 없다.

## 프로필, 팔로우, 차단, 표시 설정

`src/iidx/profile/`, `block.rs`, `preference.rs` 에 있다.

| 주소 | `data` | 실패 |
| --- | --- | --- |
| `GET·PATCH /api/iidx/profiles/me` | `{ userId, handle, name, bio, avatarKey, avatarUrl, isPublic }` | 409 `HANDLE_TAKEN`, 400 `INVALID_AVATAR` |
| `GET /api/iidx/profiles/{handle}` | 프로필. 메일, 계정 id, IIDX ID 는 넣지 않는다 | 404 `PROFILE_NOT_FOUND` |
| `GET /api/iidx/profiles/{handle}/records` | `{ records }`. 메모는 넣지 않는다 | 404 `PROFILE_NOT_FOUND` |
| `PUT·DELETE /api/iidx/profiles/{handle}/follow` | 바뀐 프로필 | 404, 400 `CANNOT_FOLLOW_SELF` |
| `GET /api/iidx/users?page=` | `{ users, pagination }` 20명. 공개했고 기록을 바꾼 적이 있는 사람 | 400 `VALIDATION_ERROR` |
| `GET /api/iidx/blocks`, `PUT·DELETE /api/iidx/blocks/{handle}` | `{ users }` | 404 `USER_NOT_FOUND`, 400 `VALIDATION_ERROR` |
| `GET·PATCH /api/iidx/preferences/display` | `{ userId, preferences: { versionDisplay, logoOpacity } }` | |
| `GET /api/iidx/sitemap` | `{ posts: [{ id, updatedAt }], profiles: [{ handle, updatedAt }] }`. 저마다 2,000개까지 | 500 |

- 없는 핸들, 형식이 틀린 핸들, 남의 비공개 프로필은 답이 같다. 관리자에게도 그렇다.
- 서버의 실패는 프로필이 503 `PROFILE_UNAVAILABLE`, 사용자 목록이 503 `USERS_UNAVAILABLE`, 표시 설정이 503 `PREFERENCES_UNAVAILABLE` 이고 나머지는 500 이다. 문구는 하는 일마다 나누지 않았다.
- 핸들이 겹치는지는 유일 제약이 정한다. 미리 읽어 보지 않는다.
- 사진을 바꾸면 앞의 사진을 지운다. 저장소가 실패하면 프로필은 저장되고 `iidx_file` 의 행이 남는다.
- 프로필이 없는 옮긴 계정은 내 프로필을 읽거나, 자기의 기본 핸들을 열거나, 글이나 댓글을 쓸 때 프로필을 얻는다(`ensure_profile`).
- sitemap 은 원본에 주소가 없던 것이다. 화면을 그리는 서버가 부르고 저장도 그쪽에서 한다. 두 목록의 순서를 바꾸지 않는다. 화면이 첫 항목의 시각을 쓴다. 프로필의 순서는 프로필을 고친 시각이고, 적힌 시각은 기록과 견줘 늦은 쪽이다.

## 파일

`src/iidx/file.rs` 에 있다. 저장소는 `IIDX_R2_URL` 하나이고 hub 의 것과 따로다.

| 주소 | 답 | 실패 |
| --- | --- | --- |
| `POST /api/iidx/uploads` (`file`, `purpose=avatar\|board`) | `{ id: 키, url: '/api/files/' + 키 }` | 503 `FILE_STORAGE_UNAVAILABLE` → 413 → 415 → 400 `VALIDATION_ERROR` → 429 `RATE_LIMITED` |
| `GET /api/iidx/files/{키}` | 그림. 1년 동안 저장한다 | 404 `FILE_NOT_FOUND`, 503 |

- **키의 모양 `^(avatar|board)/[0-9a-f-]{36}\.(jpg|png|webp|gif)$` 과 화면의 주소 `/api/files/<키>` 를 바꾸지 않는다.** 저장된 글에 들어 있다. nginx 가 `/api/*` 를 `/api/iidx/*` 로 넘겨야 옛 글의 그림이 열린다.
- 형식은 파일의 앞부분으로 정한다. 브라우저가 적은 형식은 보지 않는다. 화소 수도 보지 않는다. 사진은 2MiB 이고 GIF 를 받지 않는다. 본문 그림은 4MiB 다. nginx 의 `client_max_body_size` 는 4MiB + 64KiB 이상이어야 한다.
- 한 시간에 30개다. 잠그지 않고 세므로 함께 보내면 조금 넘을 수 있다. 저장소를 기다리는 동안 계정을 잡아 두지 않으려는 것이고 원본도 같다.
- 올리기는 한꺼번에 8개까지 받는다. 본문을 읽기 전에 차례를 기다리고, 기록할 때까지 차례를 쥔다. 10초 안에 차례가 오지 않으면 503 이다. 그보다 먼저 모든 앱이 함께 쓰는 본문의 자리(`apps.md` 5절)를 30초까지 기다린다. 파일이 모두 메모리에 있어서 정한 것이고 원본에는 없다. 한 시간의 개수는 원본처럼 파일을 받은 뒤에 센다.
- 저장소에는 모두 세 번까지 보내고, 답이 시작될 때까지 합쳐 10초를 기다린다. 받는 데 걸리는 시간은 세지 않는다.
- 저장한 뒤 기록하지 못하면 저장한 것을 지운다. 올린 사람이 창을 닫아도 끝까지 한다.
- 저장소의 객체에 `Cache-Control` 을 적지 않는다. 원본은 적었지만 파일은 이 주소로만 나가고, 머리글은 여기서 붙인다.

## 게시판

`src/iidx/board/` 에 있다. 본문의 규칙은 `content.rs` 이고 공용 `rich_text` 로 검사한다.

| 주소 | `data` |
| --- | --- |
| `GET /api/iidx/board/posts?page=` | `{ notices: 5개, posts: 20개, pagination }` |
| `POST /api/iidx/board/posts`, `GET·PATCH /api/iidx/board/posts/{id}` | 글 전체 |
| `DELETE /api/iidx/board/posts/{id}`, `DELETE /api/iidx/board/comments/{id}` | `{ id }` |
| `GET /api/iidx/board/posts/{id}/comments?page=` | `{ comments: 30개, pagination }` |
| `POST /api/iidx/board/posts/{id}/comments` | 댓글 |
| `GET /api/iidx/board/mine` | `{ posts: 5개, comments: 남이 단 8개 }` |

- 공지는 관리자만 쓰고 고치고 지운다. 일반 글은 쓴 사람만 고치고, 쓴 사람과 관리자가 지운다. 비밀번호로 들어온 관리자는 자기가 쓴 공지도 고치지 못한다.
- 차단한 사람의 일반 글과 댓글은 목록과 개수에서 빠진다. 공지는 남고, 주소로 열면 보인다.
- 10분에 글 5개, 댓글 20개다. **계정의 행을 잠그고 센다.** 잠그지 않으면 함께 보낸 요청이 한도를 지나간다. 글은 권한, 본문, 한도의 순서로 본다.
- 댓글을 지울 때는 글을 먼저 잠근다. 글을 지우는 요청과 순서가 같아야 서로 기다리지 않는다.
- 글을 지워도 그림은 남는다. 다른 글이 쓸 수 있다. 아무도 보여 주지 않는 그림은 정기 작업 `iidx/purge-pictures` 가 올린 지 7일 뒤에 지운다. 무엇을 지울지는 `src/iidx/purge.rs` 의 `IS_UNUSED` 하나가 정한다. **그림의 키나 주소를 담는 열을 더하면 이 조건에 꼭 더한다.** 지금 보는 곳은 프로필의 사진과 글의 본문이다. 지우지 못한 것은 기록이 남아 다음에 다시 한다.
- 본문은 `longtext` 에 원본과 같은 글자로 저장한다. 읽을 때는 다시 검사하지 않는다. 규칙이 생기기 전의 글도 보여야 한다.
- 원본과 다른 것: JSON 이 128층을 넘으면 코드가 `INVALID_CONTENT` 가 아니라 `VALIDATION_ERROR` 다. 화면의 문구는 같다.

## 곡 목록

| 주소 | `data` |
| --- | --- |
| `GET /api/iidx/catalog` | `{ charts, source }`. 지금 표에 있는 곡만, 난이도 H, A, L 순서로, 그 안에서는 곡 id 순서로 준다 |
| `GET /api/iidx/catalog/state` | `{ generation }`. 목록이 바뀌면 달라지는 글자다. 화면을 그리는 서버가 목록을 저장할 때 열쇠로 쓴다 |

- 읽지 못하면 503 `CATALOG_UNAVAILABLE` 이다.
- 화면이 곡명으로 다시 정렬하므로 이 순서는 곡명이 같은 패턴끼리의 앞뒤를 정한다. 원본은 순서를 적지 않아 넣은 순서로 나왔고, 한 곡의 패턴은 늘 H, A, L 순서였다.
- `POST /api/iidx/catalog/sync` 는 관리자가 지금 받게 한다. `{ source }` 를 주고, 실패는 429 `SYNC_COOLDOWN` 과 503 `SYNC_FAILED` 다.
- 정기 작업 `iidx/sync-catalog` 이 날마다 받는다(`jobs.md`). 이것이 부르는 `Iidx::sync_catalog_daily` 는 오늘(UTC) 받았으면 지금 상태를 주고, `Iidx::preview_catalog_daily` 는 원본을 받아 해석만 하고 저장하지 않는다. 원본의 `GET /api/catalog/sync` 는 만들지 않는다. `Iidx::sync_catalog` 는 늘 받는다. 시도한 뒤 60초 동안은 `SyncError::Cooldown` 이다. 함께 부르면 한 번만 받는다.
- 표의 모양이 하나라도 다르면 전체를 버리고 앞의 목록을 남긴다. 빠진 곡은 지우지 않고 `is_active` 만 끈다. 기록이 그 곡을 가리킨다.
- 곡명은 255자, 버전은 64자까지다. 넘는 것이 하나라도 있으면 갱신이 실패하고 앞의 목록이 남는다. 원본에는 한도가 없다.
- 표 안에 `<template>` 이나 `<select>` 가 있으면 실패한다. 해석기마다 글자를 다르게 읽어 곡 id 가 원본과 달라질 수 있다. 원본은 받는다.
- 맞춤 키(`match_key`)는 유니코드 17 에서 더해진 기호와 결합 문자가 든 제목에서 원본과 다르다. `regex` 크레이트의 표가 그보다 오래됐다. 곡 id 는 관계없다.
- **곡 id 의 규칙(`src/iidx/chart_title.rs`)은 바꾸지 않는다.** 저장된 기록과 배포된 크롬 확장이 같은 규칙으로 id 를 만든다. JavaScript 의 공백은 Rust 의 것과 다르므로 `javascript::text` 를 쓴다.

## 원본과 견준 자료

`tools/compare/golden/iidx` 에 있다. `cargo test iidx` 가 읽는다.

| 파일 | 내용 |
| --- | --- |
| `catalog-{normal,hard,intro}.html` | 원본의 시험 자료. Google Sheets 가 준 세 장 |
| `catalog.json` | 세 장의 해석 결과 전체와, 표를 바꾸거나 작게 만든 경우의 결과와 오류 문구 |
| `catalog-title.json` | 666곡과 특수한 글자 18개의 곡 id 와 맞춤 키 |
| `chart-id.json`, `chart-match-key.json` | 규칙 하나씩을 보는 제목 |
| `import-plan.json` | 가져오기의 병합. 원본의 병합 시험의 입력과 그 사이의 경우 |
| `import-input.json`, `record-input.json` | 가져오기와 기록 저장의 본문을 받는지 |
| `profile-input.json`, `display-input.json`, `post-input.json`, `comment-input.json` | 프로필, 표시 설정, 글, 댓글의 본문을 받는지와 다듬은 글자 |
| `board-id.json`, `file-key.json`, `page-number.json` | 글 번호, 파일의 키, 쪽 번호를 받는지 |
| `comment-excerpt.json` | 댓글의 미리보기 |
| `rich-text.json` | 게시판의 본문 검사 |

원본을 Bun 으로 불러 뽑았다. 뽑는 함수와 입력은 `tools/compare/src/apps/iidx/golden*.ts` 에 있다. `tools/compare` 에서 `SITES_ORIGIN_DIR=<단일 앱> bun run golden iidx` 로 다시 만들고 `--check` 를 붙이면 같은지만 본다.
