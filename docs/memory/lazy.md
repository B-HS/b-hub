# lazy: 개발 도구 설정의 동기화

작성: 2026-12-26. 맥 앱이 여러 컴퓨터의 개발 도구 설정을 맞출 때 쓰는 서버다. 이미 설치된 앱은 스스로 업데이트하지 않으므로 주소와 답의 모양을 바꿀 수 없다. 화면은 없다. 앱을 두는 공통 규칙은 `apps.md` 에 있다.

## 1. 주소

앱은 자기 호스트의 `/api/*` 와 `/auth/github*` 를 부른다. 앞단이 `/api/x` 는 `/api/lazy/x` 로, `/auth/x` 는 `/api/lazy/auth/x` 로 바꿔 넘긴다. 30x 로 옮기지 않는다.

| 앱이 부르는 주소 | 권한 | 답 |
| --- | --- | --- |
| `GET /api/health` | 공개 | `{ status: "ok" }` |
| `GET /api/catalog` | 공개 | `{ recipes, updatedAt }` |
| `GET /api/profile` | 토큰 | `{ userId, updatedAt, environments, customRecipes }` |
| `PUT /api/profile` | 토큰 | 저장한 뒤의 프로필 |
| `GET /auth/github` | 공개 | 302. hub 의 로그인으로 간다 |
| `GET /auth/github/callback` | 시작한 브라우저 | 302. 앱으로 돌아간다 |

- 성공은 `{ success, data }`, 실패는 `{ success, error: { code, message } }` 다. 앱은 상태 코드를 보지 않고 `message` 를 그대로 보이므로 문구는 원본의 영어다.
- 없는 주소와 틀린 메서드는 모두 404 다. 개발용 로그인(`POST /api/auth/dev`)도 원본의 운영에서처럼 404 다.
- 토큰을 본문보다 먼저 본다. 깨진 본문도 토큰이 없으면 401 이다.
- 카탈로그는 `assets/lazy/catalog.json` 이다. 파일을 바꾸면 `src/lazy/catalog.rs` 의 `UPDATED_AT` 도 바꾼다.
- 쿠키로는 아무것도 하지 않으므로 출처를 확인하지 않는다. 원본이 붙이던 `Access-Control-Allow-Origin: *` 는 뺐다. 부르는 웹 화면이 없다.
- 원본처럼 앱의 요청 한도는 없다. 로그인의 한도는 hub 의 `sso` 가 맡는다.

## 2. 토큰

HS256 JWT 이고 내용은 `{ sub, login, exp }` 다. 30일이고 갱신이 없다.

- **`sub` 는 hub 의 id 가 아니라 GitHub 번호다.** 원본이 준 토큰이 그대로 통하고, 되돌려도 원본이 읽는다. 답의 `userId` 도 이 값이다.
- 요청마다 `account` 에서 그 번호의 hub 사용자를 찾는다. 없거나 정지됐으면 401 이다. 앱은 401 을 받아도 토큰을 지우지 않으므로, 사용자가 로그아웃하고 다시 로그인해야 한다.
- 서명 키는 `LAZY_JWT_SECRET` 이다. 비우면 프로필과 로그인 시작이 503 이고, 콜백은 앱으로 `SERVICE_NOT_CONFIGURED` 를 보낸다. 시험 환경에서는 비우거나 시험용 값을 쓴다.
- 급히 막으려면 사용자를 정지하거나 `LAZY_JWT_SECRET` 을 바꾼다. 키를 바꾸면 모든 사람이 다시 로그인한다.

## 3. 로그인

`Auth::depart` 와 `Auth::arrive` 를 쓴다. lazy 의 콜백까지 온 요청은 늘 앱의 주소로 끝난다. 다른 답을 주면 로그인 창이 닫히지 않는다. hub 가 한도나 DB 오류로 넘겨주지 못한 때도 콜백으로 돌아와 앱에 `INTERNAL_ERROR` 를 보낸다. 제공자에서 hub 로 돌아오는 주소(`/api/auth/callback/github`)의 DB 오류와, lazy 의 주소가 설정되지 않은 것은 예외다. 창에 hub 의 답이 남으므로 사용자가 창을 닫고 잠시 뒤 다시 한다.

| 결과 | `Location` |
| --- | --- |
| 성공 | `lazyenvironment://auth#token=…&login=…`. 두 값은 `encodeURIComponent` 와 같게 적는다 |
| 실패 | `lazyenvironment://auth#error=<코드>` |

| 코드 | 언제 |
| --- | --- |
| `OAUTH_CODE_MISSING` | 코드가 없다. GitHub 에서 거절한 때도 같다 |
| `OAUTH_STATE_MISMATCH` | 시작한 브라우저가 아니거나 10분이 지났다 |
| `OAUTH_EXCHANGE_FAILED` | 코드가 틀렸거나 이미 썼거나 다른 사이트의 것이다 |
| `OAUTH_PROFILE_FAILED` | hub 가 들이지 않는다. 정지, 이메일 없음, 이을 수 없는 계정 |
| `SERVICE_NOT_CONFIGURED` | 서명 키나 hub 의 GitHub 설정이 없다 |
| `INTERNAL_ERROR` | 예상하지 못한 오류. 원본은 뒤에 오류의 이름을 붙였다 |

- `login` 은 GitHub 아이디가 아니라 hub 의 이름이다. 앱은 보이기만 한다.
- hub 에 이미 로그인돼 있으면 GitHub 를 거치지 않는다. Google 로만 들어온 사람은 GitHub 로 한 번 보낸다. 그래도 GitHub 계정이 없으면 `OAUTH_PROFILE_FAILED` 다. 두 번째인지는 쿠키의 `next` 로 안다.
- GitHub 의 이메일이 hub 의 이메일과 다르면 새 hub 사용자가 생기고, lazy 의 자료도 그 사용자의 것이 된다. 그 브라우저에 있던 앞의 hub 로그인은 끝난다. 이메일이 같으면 `OAUTH_PROFILE_FAILED` 다. Google 로 쓰던 사람은 먼저 hub 에서 GitHub 계정을 연결한다.
- 다른 사이트가 연 시작은 앱의 첫 주소로 보낸다. 그 주소에는 화면이 없다.

## 4. 프로필

표 두 개(`lazy_environments`, `lazy_custom_recipes`)이고 hub 의 `user` 를 가리킨다. 사용자를 지우면 함께 지워진다.

- `PUT` 은 전부를 바꾼다. 보내지 않은 행은 지운다. 같은 사용자의 요청은 `user` 행을 잠가 차례로 한다. 나중 것이 이긴다.
- 내용이 같은 행은 옛 시각을 지킨다. `recipe` 는 키를 정렬한 JSON 글자(`javascript::json::to_sorted_string`)로 저장하고 견준다. 앱이 키를 매번 다른 순서로 보내기 때문이다. 그래서 열이 `json` 이 아니라 `longtext` 다.
- `recipeId` 는 대소문자, 악센트, 뒤의 공백을 가린다.
- 원본에 없던 제한: `recipeId` 255자, `pinnedVersion` 과 `customPath` 65,535바이트, 목록마다 1,000개, 본문 5MiB. 앞의 셋은 400, 본문은 413 이다.
- 32KiB 를 넘는 JSON 은 `heavy::run` 의 `Shared` 줄에서 읽는다. 차례가 오지 않으면 503 이다. 저장한 뒤 답을 만들다가 503 이 될 수도 있지만 같은 내용을 다시 보내면 된다.
- 순서는 `utf8mb4_0900_as_cs` 로 정렬해 원본의 `localeCompare` 와 맞췄다. 앱은 id 로 찾으므로 순서에 기대지 않는다.

## 5. 시험

- 토큰, 입력 검사, 키 정렬은 원본의 결과(`tools/compare/golden/lazy`)와 견준다.
- `tools/compare` 의 `--app=lazy` 가 원본과 나란히 견준다. 로그인은 hub 를 거치는 가운데 단계를 빼고 마지막 `Location` 을 견준다.
- 실제 GitHub 와 설치된 앱으로는 아직 해 보지 않았다.
