# trip 의 공개 API

작성: 2026-12-26. 사용자의 프로그램이 토큰으로 자기 여행을 읽고 바꾸는 주소다. 이미 쓰고 있는 프로그램이 있으므로 상태, 머리글, 본문을 바꾸지 않는다. 코드는 `src/trip/developer_api` 와 `src/routes/trip/developer_api` 에 있다.

## 1. 주소

프로그램은 `trip.gumyo.net/api/v1/…` 을 부르고, hub 는 `/api/trip/v1/…` 로 받는다.

| 주소 | 권한 | 답 |
| --- | --- | --- |
| `GET /v1/token` | `token:inspect` | 토큰의 정보와 주인의 id |
| `GET /v1/trips?page=&page_size=` | `trips:read` | 소유한 여행의 한 쪽. 마지막을 넘으면 마지막 쪽 |
| `POST /v1/trips` | `trips:write` | 201 `{ id }` |
| `GET /v1/trips/{id}` | `trips:read` | 여행과 `ETag` |
| `PUT /v1/trips/{id}` | `trips:write` | `{ id }` 와 새 `ETag` |
| `DELETE /v1/trips/{id}` | `trips:write` | `{ id, deleted: true }` |
| `GET /v1/openapi.json` | 없음 | 명세. 5분 동안 저장할 수 있다 |

토큰은 사이트에서 만든다. 로그인한 사람의 `GET` 과 `POST /developer-tokens`, `DELETE /developer-tokens/{id}` 다. 폐기하지 않은 토큰은 한 사람에 20개까지이고 전체 토큰은 만들 때 한 번만 보인다. DB 에는 해시만 있다.

## 2. 확인하는 순서

토큰 → 한도 → 권한 → 멱등 키 → 본문을 읽기 → 저장해 둔 답 → `X-Trip-Confirm` → 소유자 → `If-Match` → 본문의 내용. 여러 가지가 틀렸을 때 어떤 오류를 듣는지가 이 순서로 정해지므로 바꾸지 않는다.

- **토큰.** 쿠키와 Origin 은 보지 않는다. 폐기, 기한, trip 이나 hub 에서의 정지는 모두 같은 401 이다. 정지가 풀리면 같은 토큰이 다시 통한다.
- **한도.** 토큰마다 1분에 읽기 60번, 쓰기 20번이고 서버의 메모리에서 센다(`src/rate_limit.rs`). 서버를 다시 시작하면 0 부터 센다. 거절한 요청도 세지만 401 은 세지 않는다. `X-RateLimit-*` 는 성공과 429 에만 있고 `X-RateLimit-Reset` 은 초다.
- **본문.** 1 MiB 까지다. `/v1` 에서는 `Content-Type` 을 보지 않는다. JSON 이 아니면 다른 주소와 달리 코드가 `VALIDATION_ERROR` 다.
- **ETag.** `revision` 으로 만든다. 프록시가 압축하며 붙이는 `W/` 는 떼고 견준다.

## 3. 멱등 키

키를 맡는 것, 변경, 답을 적는 것이 트랜잭션 하나다. 실패한 요청은 키를 쓰지 않은 것과 같다.

- 같은 키로 다시 보내면 저장한 상태, 본문, `ETag` 를 준다. 확인 머리글과 여행이 있는지는 다시 보지 않는다.
- 같은 키에 다른 내용은 400 `error.idempotencyKeyConflict` 다. 명세에는 409 가 적혀 있지만 원본도 400 을 준다.
- 내용이 같은지는 방식, 공개 경로(`/api/v1/…`), 본문을 JavaScript 처럼 적은 글자의 해시로 견준다. 원본이 적은 행과도 견주므로 만드는 방법을 바꾸지 않는다. 골든 파일은 `tools/compare/golden/trip/request-fingerprint.json` 이다.
- 키의 대소문자는 가리지 않는다. 열의 정렬 규칙을 따른다.
- 30일이 지난 답과 20분 동안 끝나지 않은 키는 `remove_expired_keys` 가 지운다. `count_expired_keys` 는 같은 조건으로 세기만 한다.

## 4. 원본과 다른 것

| 것 | 원본 | 지금 |
| --- | --- | --- |
| 문구가 따로 없는 400 의 `message` | 검사 라이브러리의 영어 문장 | `error.invalidInput`. 코드는 같다 |
| `Cache-Control` | 붙이지 않았다 | `private, no-store`. 명세는 전과 같다 |
| 없는 주소 | HTML 화면의 404 | JSON 의 404 |
| 없는 메서드 | 본문 없는 405, `OPTIONS` 는 204 | JSON 의 405 |
| `If-Match: W/"…"` | 412 | 받는다 |
| `POST /developer-tokens` 의 `Content-Type` 이 JSON 이 아님 | 201 | 400 `error.invalidInput`. 사이트의 화면은 JSON 으로 보낸다 |
| `/developer-tokens` 를 바꾸는 요청이 다른 출처에서 옴 | 받았다 | 403. trip 의 다른 주소와 같다 |
| 짝이 없는 서로게이트, 범위를 넘는 숫자, 128단계 넘게 겹친 JSON | 읽었다 | 400 `error.invalidJson` |

## 5. 명세를 고칠 때

`src/trip/developer_api/openapi.json` 은 원본의 응답을 그대로 뜬 파일이다. 줄을 바꾸지 않은 채로 둔다.

비교 항목은 `tools/compare/src/apps/trip/cases/developer-api.ts` 다.
