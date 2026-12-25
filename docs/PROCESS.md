# b-hub Rust 포팅 계획

기준 원본: `/Users/hyunseokbyun/development/b-hub` `dev` 브랜치 `bd027b5` (운영 배포 2026-12-18). 작성: 2026-12-22. 상태: 1~8단계 완료(API, 이미지, 화면, 권한, 앱 연동 테스트). 남은 것은 0단계의 배포 실증과 9단계 전환이다. 운영에는 아직 배포하지 않았다. 원본에 없는 trender 는 구현했고 배포와 데이터 이전이 남았다. 아래 "trender" 참고

## 다른 컴퓨터에서 이어서 하기

`rust-migration` 브랜치를 받으면 코드와 진행 기록이 모두 있다. 아래는 git 에 없어서 따로 준비해야 하는 것이다.

1. Rust stable, Bun, Docker 를 설치한다. 2026-12-23 에 쓴 버전은 Rust 1.100.1, Bun 1.4.5 다.
2. `docker compose up -d --wait` 로 로컬 DB 를 띄운 뒤 `cargo build` 를 실행한다. 컴파일할 때 쓰는 `DATABASE_URL` 은 `.cargo/config.toml` 에 있어서 `.env` 가 없어도 빌드된다. 셸에 `DATABASE_URL` 을 export 해 두면 그 값이 우선하므로 운영 주소를 export 한 채로 빌드하지 않는다.
3. `tools/compare` 에서 `bun install` 을 실행한다.
4. 비교 도구를 쓰려면 원본(`dev` 브랜치)을 `~/development/b-hub` 에 따로 받고 의존성을 설치한다. 기준 커밋 `bd027b5` 뒤로 2026-12-23 까지 `dev` 에 추가된 변경은 의존성 업데이트뿐이다. 다른 곳에 두면 `ORIGIN_DIR` 로 경로를 알려 준다. `consumers` 와 `browser` 는 앱 저장소를 원본 폴더의 옆에서 찾는다. 블로그, 캘린더, 저장소, 이력서는 모노레포 `gumyo.net`(`dev` 브랜치, `bun install` 필요)에서 읽고, 나머지 `mail`, `Rirekisyo`, `weather`, `Banga` 는 각자의 저장소에서 읽는다.
5. `.env` 는 git 에 올라가지 않으므로 값을 채운 파일은 직접 옮긴다.

다음에 할 일은 아래 "단계" 의 0단계에서 체크하지 않은 항목이다.
## 목표와 완료 기준

b-hub 의 엔드포인트와 동작을 Rust 다운 코드로 옮긴다. `api.gumyo.net` 뒤의 서버를 바꿔도 소비자(mail, Calendar, Storage, bblog, RESUME, Rirekisyo, weather, ESP32, dashboard, Banga)가 그대로 동작해야 한다.

- 원본은 응답 모양과 동작을 확인하는 참고 자료다. JS 특유의 표기(숫자 형식, 키 순서, zod 오류 배열)는 따라 하지 않는다. (사용자 결정 2026-12-22)
- 맞춰야 하는 계약: 상태 코드, JSON 필드와 값, 오류 봉투의 `code`·`message`, 의미 있는 헤더, DB 변경 결과. 기준은 원본 `docs/reference/consumer-contracts.md` 의 "전 소비자 공통 불변 조건" 이다.
- 일부러 다르게 만든 동작은 비교 항목에 `intended` 로 이유와 함께 적는다.
- 기존 로그인 세션과 암호화된 메일·AI 자격증명이 전환 뒤에도 유효하다.
- 모든 엔드포인트의 인증·권한을 자동으로 전수 검사한다. (사용자 결정 2026-12-23)
- `bblog`, `Storage`, `Calendar`, `mail` 의 API 코드를 원본과 Rust 에 그대로 실행해 결과가 같다. (사용자 결정 2026-12-23)
- 기존 프런트엔드의 화면을 Rust hub 에 연결해 조작하는 시험이 모두 통과한다. (사용자 결정 2026-12-23)

## 범위

| 구분 | 규모 |
| --- | --- |
| 메인 앱 TypeScript | 약 40,000줄 (화면 `page/` 10,991줄 포함) |
| API 라우트 등록 | 197개, CalDAV 24개 (원본 `docs/reference/api-endpoints.md` 집계) |
| MySQL 테이블 | 53개, MongoDB 컬렉션 2개 |
| 크론 | 4개 |

범위 밖: `deploy/upload-server`, `deploy/caldav-proxy` (별도 Docker 서비스이고 hub 와 HTTP 로만 통신), `scripts/` 일회성 작업, DB 스키마 변경. 관리 API 에 필요한 열과 제약은 예외이고 "배포 전에 운영 DB 에 넣을 스키마 변경" 에 있다.

## 원본과 일부러 다르게 만든 동작

| 동작 | 원본(운영 실측) | Rust | 이유 |
| --- | --- | --- | --- |
| 입력 검증 실패 본문 | `{data, error:[zod issue], success:false}` | 표준 오류 봉투 `VALIDATION_ERROR` | 소비자 계약 문서가 호환되는 개선으로 분류. 400 은 유지 |
| 검사 순서 | 라우트에 따라 검증이 가드보다 먼저 | 항상 가드 → 검증 → 핸들러 | middleware → guard → api 구조. 비로그인 + 잘못된 본문이 400 대신 401 |
| 없는 경로 | 평문 `404 Not Found` | 오류 봉투 `NOT_FOUND` | 일부 소비자가 항상 JSON 으로 읽는다 |
| 메서드만 다른 요청 | 404 | 405 | HTTP 의미에 맞춤 |
| `/docs`, `/swagger` | 운영에 공개돼 있음 | 없음 | 원본 코드의 의도는 운영 비공개 |
| `localhost` Origin | 운영에서 허용됨 | 거부 | 원본 코드의 의도는 개발 전용 |
| 오류 응답의 `details` | 운영에서 노출될 수 있음 | 없음 | 원본 코드의 의도는 개발 전용. 사유는 로그에만 남긴다 |
| 오류 응답의 `fields`, `existing` | 없음 | 틀린 값의 경로, 이유 이름, 한도와 이미 있는 파일만 알린다 | 화면이 틀린 칸을 가리킬 수 있게 한다. 보낸 값과 내부 문구는 넣지 않는다 |

도메인별로 다르게 만든 동작:

| 도메인 | 동작 | 이유 |
| --- | --- | --- |
| 공통 | 숫자가 아닌 ID 는 400 | 원본은 경로마다 400·404·500 이 섞여 있다 |
| 공통 | 요청 한도를 본문 검증보다 먼저 센다. 실패한 요청도 한도에 들어간다 | 검사 순서를 미들웨어 → 가드 → 핸들러로 통일 |
| 공통 | 너무 큰 본문은 413 `PAYLOAD_TOO_LARGE` | 원본은 플랫폼이 평문으로 거절 |
| 공통 | API 키의 마지막 사용 시각은 5분 단위로 기록 | 요청마다 쓰지 않기 위해 |
| 공통 | 쿠키가 있는 쓰기 요청은 신뢰하는 출처에서만 받는다. 역할로 여는 관리 기능은 읽기도 `gumyo.net` 에서만 받는다. 블로그가 직접 부르는 것(`/api/blog/admin`, `/api/blog/images`, 글·카테고리·태그·메시지 쓰기)은 블로그, `PATCH /api/resume/web` 은 이력서 사이트에서도 받는다. 사용자를 보고 지우는 `/api/blog/admin/users` 는 블로그에서도 받지 않는다. `TRUSTED_ORIGINS` 에 적은 출처에서는 로그인하고 본인의 것만 다룬다. `COOKIE_DOMAIN` 이 빈 로컬에서만 그 출처가 블로그와 이력서 사이트를 대신한다. `Origin` 이나 쿠키가 없는 요청에는 적용하지 않는다 | 다른 사이트가 로그인한 사용자의 쿠키로 요청하지 못하게 한다 |
| 공통 | 쿠키가 있으면 JSON 본문의 형식이 `application/json` 이어야 한다. 아니면 400 이고, `/api/auth` 는 원본처럼 415 다. 본문이 없는 요청에는 적용하지 않는다 | 위와 같다 |
| 공통 | 로그인한 응답, 쿠키를 주는 응답, 관리 경로의 응답은 `private, no-store` | 원본은 본인 데이터에도 `public` 이 붙는다 |
| 공통 | 429 에 `Retry-After` 를 붙인다. 최근 24시간을 세는 키와 토큰의 한도에는 없다. 댓글의 분당 한도와 하루 한도를 모두 넘기면 더 오래 기다리는 쪽의 머리글을 준다 | 화면이 기다릴 시간을 안내한다 |
| 공통 | 파일 양식이 아닌 업로드, UTF-8 이 아닌 경로, 되풀이된 쿼리의 400 도 오류 봉투로 준다. `/api/auth` 는 전처럼 평문이다 | 전에는 평문이라 화면이 JSON 으로 읽지 못했다 |
| 공통 | 실패 기록의 `details` 에 `userId` 를 남긴다 | 사용자별로 실패를 찾는다 |
| 공통 | 36자를 넘는 `x-correlation-id` 는 기록하지 않고, 접속 주소는 45자까지만 기록한다 | 열에 들어가지 않는 머리글을 보내면 실패 기록이 통째로 사라졌다. 기기가 기록을 보낼 때는 500 이었다 |
| 공통 | 본문과 쿼리의 검증 실패는 틀린 칸과 이유만 기록하고 보낸 값은 남기지 않는다 | 모양이 틀린 비밀번호와 키가 기록에 남지 않게 한다 |
| 인증 | 이메일·비밀번호 로그인, 비밀번호 재설정, 이메일 변경, 탈퇴 경로는 404 | 원본 설정에서 꺼져 있어 실패만 하는 경로다 |
| 인증 | 관리자가 비밀번호를 정하는 요청은 400 `EMAIL_PASSWORD_DISABLED` | 비밀번호로 로그인할 수 없으므로 쓰지 못할 값을 저장하지 않는다 |
| 인증 | 정의된 역할만 줄 수 있다 | 원본은 아무 문자열이나 역할로 저장한다 |
| 인증 | `/api/auth/token` 의 목록·발급이 동작한다 | 원본은 better-auth 가 먼저 받아 항상 404 |
| 인증 | 세션은 `get-session` 에서만 연장한다 | 원본은 다른 API 도 연장하지만 쿠키를 다시 주지 않아 브라우저의 쿠키가 먼저 끝난다. 관리 화면의 "최근 접속" 은 하루 단위로만 바뀐다 |
| 인증 | `get-session` 에 `permissions` 와 `timezone` 이 있다 | 화면이 역할 이름을 비교하지 않게 한다 |
| 인증 | `CONSOLE_URL` 이 있으면 돌아갈 곳이 없는 로그인과 실패를 그 화면으로 보낸다. 메일과 Spotify 연결도 같고, 연결 중에 로그인이 끊기면 401 대신 로그인 화면으로 보낸다. 그 화면으로 돌아가는 주소에는 이메일과 Spotify 사용자 ID 를 싣지 않는다. 우리 도메인이 아닌 시험 주소여도 CORS 를 허용하고 돌아갈 곳으로 받는다 | 관리 화면을 `gumyo.net` 으로 옮긴다. 값이 없으면 전과 같다 |
| 인증 | 돌아갈 주소에 든 한글과 제어 문자는 퍼센트 문자로 바꿔 보낸다. 로그인, 메일 연결, Spotify 연결이 같다 | 전에는 로그인을 마친 뒤 400 이 나거나 갈 곳 없는 302 가 나갔다 |
| 블로그 | 이미지 업로드 완료를 업로드 서버 키 없이 부르면 401 | 가드 순서 |
| 블로그 | 있는 이름으로 태그나 카테고리를 만들면 새로 만들지 않고 그 항목을 준다. 대소문자만 다르면 같은 이름이고, `バス` 와 `パス`, `cafe` 와 `café` 처럼 탁점이나 악센트가 다르면 다른 이름이다(`utf8mb4_0900_as_ci`). 이 규칙에서는 히라가나와 가타카나, `①` 과 `1` 도 같은 이름이다. 숨긴 카테고리면 숨긴 채로 `isHide: true` 를 준다 | 이름이 겹치지 않게 유일 제약을 건다. 운영에는 열의 조합 규칙을 바꾼 뒤에 제약을 건다. 순서가 바뀌면 탁점만 다른 이름을 만들 때 500 이 난다. 원본 블로그 편집기는 `isHide: true` 를 받지 못해 숨긴 이름이면 만들지 못했다고 알린다 |
| 블로그 | 블로그와 `gumyo.net` 이 아닌 사이트에서 읽으면 편집자와 관리자에게도 방문자용 응답을 준다. 초안, 예약 글, 숨긴 글, 남의 비밀 댓글, 쓰지 않는 태그가 빠진다. 본인의 비밀 댓글은 보인다 | 다른 사이트가 로그인한 편집자의 쿠키로 공개하지 않은 글을 읽지 못하게 한다 |
| 블로그 | 글의 태그는 id 순서다 | 태그 이름에 유일 제약을 걸면 DB 가 읽는 색인에 따라 순서가 바뀐다 |
| 캘린더 | `isAllDay` 와 `exdate` 를 보내지 않으면 기존 값을 유지 | 원본은 지운다. Calendar 앱에서 종일 일정의 그룹만 옮기면 시간 일정으로 바뀌던 문제가 사라진다 |
| 캘린더 | `sequence` 는 127 에서 멈춘다. 동기화는 토큰 뒤에 바뀐 일정만 돌려준다 | 원본은 컬럼 범위를 넘으면 500, 토큰과 무관하게 전부 반환 |
| 캘린더 | ICS·CalDAV 로 내보낼 때 반복 종료 시각을 UTC 로 바꾸고, 제외한 회차에 시간대를 붙인다 | 원본은 사용자 시간대의 시각을 그대로 UTC 라고 적어 CalDAV 로 오갈 때마다 종료 시각이 9시간씩 늘어난다 |
| AI | 스트림에 `X-Accel-Buffering: no` 추가 | nginx 가 스트림을 모아 두지 않게 하기 위해 |
| 날씨 | 사용량을 요청당 한 번만 센다 | 원본은 두 번 센다 |
| 메일 | 바꿀 항목이 없는 계정 수정은 200 | 원본은 500 |
| 화면 | 쿠키에 `Secure` 를 붙이고 `<!DOCTYPE html>` 을 넣는다 | 원본은 빌드 설정 문제로 `Secure` 가 빠져 있다 |
| 화면 | 작업 뒤 돌아가는 주소가 모든 필터를 유지한다. 잘못된 이력서 JSON 은 무시하지 않고 알린다 | 원본은 일부 필터를 잃고, 잘못된 JSON 을 버린 채 저장됐다고 표시한다 |
| 화면 | 역할을 여러 개 고를 수 있고, 볼 수 없는 메뉴와 대시보드 구역은 보이지 않는다 | 역할별 권한 추가 |
| 메일 | 허용되지 않는 확장자는 422 | 원본은 상태 코드가 빠져 500 |
| 메일 | IMAP 연결 실패는 502 `MAIL_PROVIDER_ERROR` | 원본은 지난 메일 동기화에서만 500 |
| 메일 | 이미 저장한 메일은 읽음·별표·임시보관 상태만 갱신 | 메일 본문은 바뀌지 않는다. 본문을 다시 쓰면 전문 검색 색인도 다시 만든다 |
| 메일 | 여러 Gmail 메일의 라벨 변경은 `batchModify` 한 번으로 보낸다 | 원본은 메일마다 요청 |
| 메일 | 텍스트 파일도 첨부할 수 있다 | 원본은 Bun 이 형식 뒤에 `;charset=utf-8` 을 붙여 자기 검사에 걸린다(422) |
| 메일 | 첨부 사본은 응답을 보낸 뒤 저장한다 | 내려받기 시간을 줄이기 위해 |
| 이미지 | 태그가 없는 글의 썸네일에 빈 상자를 그리지 않는다. 글꼴에 없는 글자는 다른 내장 글꼴로 그린다 | 원본은 빈 상자나 네모를 그린다 |
| 공통 | 요청의 날짜가 UTC 로 0~9999년 밖이거나 초가 60(윤초)이면 400 `VALIDATION_ERROR` 다. 메일의 날짜가 이 범위 밖이면 날짜가 없는 것으로 본다 | DB 가 담지 못하는 값이다 |
| 공통 | 파일 이름의 자모로 나뉜 한글을 합쳐서 저장한다. 드라이브, 메일 첨부, AI 첨부가 같다. 드라이브의 이름 검색은 나뉜 이름과 합쳐진 이름을 모두 찾는다 | 맥에서 올린 이름은 자모로 나뉘어 있어 검색창에 친 글자와 맞지 않는다 |
| 공통 | 저장소의 공개 주소는 경로를 조각마다 인코딩한다. 드라이브, 메일 첨부, AI 첨부의 `url` 이 바뀐다. 블로그 그림은 키가 영문이라 같다 | `#`, `?`, `%` 가 든 이름의 주소가 열리지 않았다 |
| 공통 | API 토큰, 날씨 키, Spotify 키, 위젯 토큰은 종류마다 사용자당 20개까지 만든다. 만료된 것도 폐기할 때까지 센다. 넘으면 400 `CREDENTIAL_LIMIT_EXCEEDED` 다. 옛 화면에서 발급할 때도 같다 | 끝없이 쌓이지 않게 한다 |
| 인증 | 마지막 관리자의 역할을 빼거나, 차단하거나, 지우는 요청은 409 `LAST_ADMIN` 이다. `set-role`, `update-user`, `ban-user`, `remove-user` 와 `DELETE /api/blog/admin/users/{id}` 가 같다. 차단된 관리자는 세지 않고 기간이 끝난 차단은 센다. 블로그의 주소는 자기 자신이면 400 이고, 없는 사용자는 전처럼 200 이다 | 관리자가 한 명도 남지 않으면 아무도 역할을 되돌릴 수 없다. 두 관리자가 동시에 서로를 빼도 한 명은 남는다 |
| 로그 | `log_events.created_at` 을 밀리초까지 저장한다 | 열의 기본값은 초 아래를 버린다. 그러면 `before` 로 해결할 때 그 뒤 같은 초에 생긴 오류까지 해결된다 |
| 로그 | `GET /api/logs` 의 `to` 에 날짜만 오면 그날 끝까지 찾는다 | 원본은 그날 0시로 읽어 고른 날의 기록이 빠진다 |
| 로그 | `/api` 요청을 `api_request_log` 에 기록한다. 상태 확인, 기기의 로그 전송, metrics 수집, Spotify 위젯은 빼고, 경로의 토큰은 가리고 쿼리는 저장하지 않는다. 1초 또는 200건 단위로 모아서 넣는다. 90일이 지나면 정기 정리가 지우고 응답에 `requestLogDeleted` 가 늘어난다 | 관리 화면의 요청 기록과 시간별 요청 수에 쓴다. 원본은 이 표에 더 쌓지 않는다 |
| metrics | 토큰 머리글이 없고 로그인했으면 역할로 확인한다. admin 과 operator 는 토큰, 기기, 기록을 읽고 토큰을 관리한다. 권한이 없으면 403 `FORBIDDEN`, 끝난 세션이면 401 `UNAUTHORIZED` 다. 토큰도 로그인 쿠키도 없으면 전처럼 401 `METRICS_TOKEN_INVALID` 다. 토큰을 보내면 로그인과 관계없이 토큰으로 판단한다 | 관리 화면이 metrics 토큰 없이 쓴다 |
| 블로그 | 글 목록에서 `status` 와 `isHide` 를 함께 적용한다 | 원본은 `status` 가 있으면 `isHide` 를 무시한다. 관리 화면이 두 조건을 함께 고를 수 있게 한다 |
| 블로그 | 글 목록의 항목에 `revision`(글을 볼 권한이 있는 사람에게만)과 `match`(검색어가 있을 때만)가 있고, 편집기용 글의 `draft` 에 `categoryName`, `tags`, `images`, `readingMinutes` 가 있다 | 목록에서 바로 저장하고, 검색 결과와 미리보기를 요청 하나로 그린다 |
| 블로그 | 글 조회에 `track=false` 를 보내면 조회수를 세지 않는다. 보내지 않으면 원본처럼 매번 센다 | 새 앱은 `POST /api/blog/posts/{id}/view` 로 따로 알리므로 두 번 세지 않게 한다 |
| 블로그 | 글을 만들 때 `createKey` 를 보내면 같은 값으로 다시 온 요청에 처음 만든 글의 지금 상태를 준다. 본문이 달라도 덮어쓰지 않는다 | 응답을 받지 못한 편집기가 다시 보내도 글이 하나만 생기게 한다 |
| 블로그 | 태그와 카테고리 이름의 앞뒤 공백을 지운다. 공백만 있으면 400 이다 | 눈으로 구별되지 않는 이름이 생기지 않게 한다 |
| 블로그 | 사이트 링크를 저장해도 규칙에 맞지 않는 링크(허용하지 않는 주소, 아이콘, 구역)를 지우지 않는다. `removeInvalidIds` 에 적은 것만 지운다. 링크를 지우는 저장은 `site:delete` 도 확인한다 | 원본은 화면에 보이지 않던 링크까지 말없이 지운다 |
| 블로그 | 댓글의 수정 시각은 본문이 바뀐 때만 바뀐다. 대소문자만 바꿔도 바뀐 것으로 본다. 관리자가 숨기거나 다시 보여도 그대로다 | 비밀 여부만 바꿔도 "수정됨" 이 붙던 문제를 고친다 |
| 블로그 | 관리자의 숨김을 `comments.moderated_at` 에 따로 저장한다. `isHide` 는 작성자의 비밀 설정과 관리자의 숨김 가운데 하나라도 참이면 참이다. 관리자가 다시 보여도 작성자의 비밀 댓글은 공개되지 않는다. 관리자가 숨긴 동안 작성자가 본문과 함께 보낸 `isHide: true` 는 저장하지 않는다. `isHide` 만 보내면 저장한다 | 관리자의 조치가 작성자의 설정을 지우지 않게 한다. 원본의 수정 폼은 가려진 상태를 본문과 함께 그대로 다시 보내므로 그때의 `true` 로는 작성자의 뜻을 알 수 없다 |
| 블로그 | 블로그와 `gumyo.net` 이 아닌 신뢰하는 사이트에서 댓글을 쓰고 고치고 지울 때는 편집자와 관리자도 방문자와 같다. 공개하지 않은 글에는 쓰지 못하고 쓰는 한도도 적용한다 | 읽기와 같은 규칙이다 |
| 캘린더 | 기간과 달 조회가 제외한 회차를 주지 않고, 기간 전에 시작해 기간 안으로 이어지는 회차를 준다. 항목마다 `occurrenceId` 와 `occurrenceDate` 가 있다 | 원본은 `EXDATE` 를 무시해 지운 회차가 화면에 남고, 달을 넘는 회차가 빠진다 |
| 캘린더 | 날짜, 시각, 종일 여부 중 하나라도 보내면 저장된 값과 합친 결과의 끝이 시작보다 앞서는지 검사해 400 을 준다 | 원본은 두 날짜를 모두 보낼 때만 검사해 순서가 뒤집힌 일정이 저장된다 |
| 캘린더 | CalDAV 로 일정을 고쳐도 색이 남는다 | 원본은 색을 지운다. 그룹은 원본도 유지한다 |
| 캘린더 | 그룹의 색은 calendar 의 9개 값과 `#rrggbb` 만 받고 아니면 400 이다. 저장된 값과 같은 색은 규칙에 맞지 않아도 받는다 | 화면이 그릴 수 없는 색을 저장하지 않는다. 옛 화면은 저장된 색을 그대로 다시 보낸다 |
| 캘린더 | 새 그룹은 맨 뒤 순서로 만들고 그 `sortOrder` 를 준다 | 원본은 항상 0 이라 순서를 정한 목록의 앞에 끼어든다 |
| 캘린더 | 구독의 토큰을 다시 발급하면 구독 전체를 준다. 255자를 넘는 이름으로 구독을 만들면 400 이다 | 화면이 다시 조회하지 않아도 된다. 긴 이름은 DB 오류로 500 이 났다 |
| 캘린더 | 한 사용자의 일정과 그룹 변경은 차례로 처리한다. 시작할 때 `user` 행을 잠근다 | 같은 일정의 회차를 동시에 고치면 한쪽이 사라진다 |
| 캘린더 | 반복의 끝이 9999년을 넘으면 9999-12-31T23:59:59 로 저장하고, ICS 와 CalDAV 의 `UNTIL` 도 9999년을 넘지 않게 쓴다 | 다시 읽을 수 없는 연도를 저장하지 않는다. `UNTIL=99991231T235959Z` 도 서울 시계로는 10000년이다 |
| 드라이브 | 파일을 열거나 보관 위치를 옮겨도 `updated_at` 이 바뀌지 않는다 | 원본은 조회할 때마다 바뀌어 수정일 표시와 정렬이 맞지 않는다 |
| 드라이브 | 실패한 업로드와 하루가 지난 준비 중, 올리는 중 업로드는 사용량에서 뺀다. 하루가 지난 올리는 중 업로드는 목록에서 숨기고 같은 파일을 다시 올릴 수 있다. `/api/drive/lifecycle/clean-uploads` 가 하루가 지난 것을 저장소의 파일과 함께 지운다 | 끊긴 업로드가 지울 수 없는 채로 용량을 차지했다 |
| 드라이브 | `jar`, `dll`, `wsf`, `hta`, `cpl`, `reg` 도 422 로 거절한다. `MAX_UPLOAD_SIZE_BYTES` 를 넘는 준비 요청은 413 `DRIVE_FILE_TOO_LARGE` 다. Google Drive 가 연결되지 않았으면 상한이 100MB 다 | storage 화면의 목록과 업로드 서버의 상한에 맞춘다 |
| 드라이브 | 준비할 때 `mimeType` 이 비면 확장자로 정한다. `html`, `htm`, `xhtml` 은 `text/html` 로 정해져 거절된다. `mimeType` 에 한글이나 줄바꿈이 있으면 422 다 | 브라우저가 형식을 모르는 hwp, log, toml 을 올릴 수 있게 한다. 저장소에는 형식을 머리글로 보낸다 |
| 드라이브 | 업로드를 끝낼 때와 공개할 때 저장소의 파일이 준비한 형식으로 저장됐는지 확인하고, 다르면 그 형식으로 바꾼다. SVG, XML 처럼 스크립트가 들 수 있는 형식은 화면에 열리지 않고 저장만 된다. 메일 첨부와 AI 첨부도 저장만 된다 | 저장된 형식을 기록과 맞추고, 올린 파일의 스크립트가 실행되지 않게 한다 |
| 드라이브 | 업로드를 끝낼 때 저장소의 형식을 바꾸지 못하면 세 번까지 시도한 뒤 실패로 기록하고, 저장한 파일을 지우고, 500 을 준다 | 업로드 서버가 완료를 다시 보내지 않는다. 실패로 끝나야 같은 파일을 바로 다시 올릴 수 있다 |
| 드라이브 | 올리는 중인 파일을 지우면 `upload_status` 를 `deleted` 로 바꿔 숨기고, 완료 요청이 오면 R2 와 Google Drive 의 파일과 행을 지운다. 완료 요청이 없으면 하루 뒤에 정리한다. 응답은 지운 파일과 같은 404 다. 행이 없거나 토큰이 다른 완료 요청이 알린 Google Drive 파일도 쓰는 곳이 없으면 지운다 | 행을 바로 지우면 그 뒤에 저장된 파일을 아무도 지울 수 없다 |
| 드라이브 | 같은 업로드를 시작하거나 끝내는 요청이 겹치면 하나만 성공하고 나머지는 500 `DRIVE_UPLOAD_EVENT_FAILED` 또는 401 이다. 파일을 동시에 올려도 용량 한도를 넘지 않는다 | 같은 파일이 두 번 저장되거나 정리 중인 업로드가 끝난 것으로 기록되지 않게 한다 |
| 드라이브 | `/download` 는 R2 를 먼저 읽고, 없거나 실패하면 Google Drive 를 읽는다. 파일 이름은 `filename*` 로도 준다 | R2 가 더 빠르다. 원본은 한글 이름이 퍼센트 문자로 저장된다 |
| 드라이브 | 공개로 바꿀 때 R2 에 없으면 100MB 까지 복사하고, 넘으면 413 이다. 공개 파일은 R2 에서 내리지 않는다. 비공개로 바꾸면 `s3_key` 를 새로 만들어 옮기고 옛 파일을 지운다. 복사나 삭제가 실패하면 공개된 채로 두고 500 을 준다 | 공개 여부의 값과 주소가 열리는지를 맞춘다 |
| 드라이브 | R2 에서 내린 파일은 `s3_key` 를 새로 만든다. 작업하는 동안 연 파일은 내리지 않는다. R2 에서 지워졌는지 알 수 없으면 Google Drive 에만 있는 것으로 기록하고 옛 키를 로그에 남긴다 | 방금 준 주소가 닫히거나, 없는 파일이 R2 에 있는 것으로 남지 않게 한다 |
| 드라이브 | 공개 파일을 저장소에서 지우지 못하면 삭제가 500 이고 기록과 Google Drive 의 파일이 남는다. 폴더를 지울 때도 같고, 폴더와 지우지 못한 공개 파일만 남는다. 비공개 파일은 전처럼 로그만 남기고 지운다 | 기록이 없어지면 열려 있는 주소를 주인이 닫을 수 없다 |
| 드라이브 | 폴더를 지우는 동안 밖으로 옮긴 파일과 폴더는 남는다. 안으로 옮긴 것은 지우지 않고 홈으로 옮긴다 | 지울 것을 고른 뒤에 옮긴 항목까지 지워지지 않게 한다 |
| 드라이브 | 이름을 바꿀 때 공백뿐인 이름과 `..` 은 400 이고, 폴더 이름의 양쪽 공백은 지운다 | 원본은 파일 이름을 `file` 로 바꾸고, 공백뿐인 폴더를 만든다 |
| 메일 | 꺼진 계정은 동기화, 지난 메일 받기, 보내기, 답장, 전달을 하지 않고 409 `MAIL_ACCOUNT_INACTIVE` 다. 읽음 표시, 이동, 삭제, 첨부 받기는 된다. 옛 관리 화면에서 꺼진 계정을 동기화하면 실패로 나온다 | 원본은 꺼도 동기화하고 보낸다 |
| 메일 | 동기화 상태를 조회해도 멈춘 지난 메일 작업을 실패로 바꾸지 않는다. 30분 넘게 멈춘 작업은 `historicalSync` 에는 없고 맨 위의 `folderId`, `lastBatchAt`, `hasMore` 에 나온다 | 원본은 조회만으로 이어받을 위치를 버린다. 메일 앱은 `historicalSync` 가 있으면 받기를 스스로 시작한다 |
| 메일 | 메일 서버에서 지우지 못한 메일은 hub 에서도 지우지 않고 `remoteFailedIds` 로 알린다. IMAP 서버에 붙인 삭제 표시도 되돌린다. 서버에 이미 없는 메일과 없어진 폴더의 메일은 지운다. 지메일이 401, 403, 429 로 답하면 나머지 메일은 묻지 않고 실패로 알린다. 읽음과 별표는 서버가 실패해도 전처럼 hub 에 남고 같은 필드로 알린다 | 원본은 실패를 기록만 하고 hub 에서 지운다. 삭제 표시가 남으면 다음에 다른 메일을 지울 때 함께 지워진다 |
| 메일 | 지메일이 아닌 계정의 메일은 서버가 옮긴 뒤에만 hub 에서도 옮긴다. 서버가 거절하면 원래 폴더에 두고 `remoteFailedIds` 로 알린다. hub 에만 있는 폴더(`__local_drafts__`)로 옮기거나 그 폴더에서 서버의 폴더로 옮길 때도 같다. 서버가 새 번호를 알려 주지 않으면 hub 에서 지우고 다음 동기화 때 다시 받는다. MOVE 가 없는 서버가 복사한 뒤 원본을 바로 지우지 않으면, 원본에 삭제 표시를 남기고 옮긴 것으로 본다. 지메일은 서버가 실패해도 전처럼 hub 에서 옮긴다. 옛 화면은 고른 메일을 하나도 옮기거나 지우지 못하면 실패로 알린다 | IMAP 의 번호는 폴더마다 달라서, 옛 번호로 옮기면 번호가 같은 다른 메일을 가리키거나 지운다 |
| 메일 | hub 에만 있는 초안은 읽음 표시, 이동, 삭제를 메일 서버에 보내지 않는다 | 메일 서버가 모르는 번호라 함께 고른 메일의 요청까지 실패한다 |
| 메일 | 계정을 만들 때 gmail 은 비밀번호를 받지 않고, 나머지 제공자는 비밀번호가, 직접 입력(`imap`)은 두 서버의 주소가 있어야 한다. 이메일과 로그인 아이디는 255자까지다. 아니면 400 이다. 옛 화면의 양식도 같다 | 원본은 쓸 수 없는 계정을 만들고, 너무 긴 값에는 500 을 준다 |
| 메일 | 사용자가 적은 메일 서버의 이름이 내부 주소를 가리키면 저장할 때 400 이고, 연결할 때마다 다시 확인한다. 점이 없는 이름과 끝에 점을 붙인 내부 이름도 받지 않는다 | 이름이 가리키는 주소까지 보고 바깥 메일 서버에만 연결한다 |
| 메일 | 계정을 지우면 저장한 메일, 폴더, 첨부의 행과 저장소에 둔 첨부 사본을 모두 지운다 | 쓰지 않는 파일과 행을 남기지 않는다. 연쇄 삭제에만 맡기지 않고 메일과 폴더를 직접 지운다 |
| 메일 | 새 메일은 제목, 본문, 첨부가 모두 비면, 답장은 본문과 첨부가 모두 비면 400 이다. 글이 없는 HTML 도 빈 것으로 보고, 그림이 있으면 비지 않은 것으로 본다 | 실수로 빈 메일을 보내지 않게 한다 |
| 메일 | 지난 메일 받기는 분당 120회, 연결 확인, 연결 변경, 관리자의 동기화는 각각 분당 20회까지다. 연결 확인은 사용자마다 동시에 2개까지 하고 나머지는 기다린다. 서버마다 20초에서 멈춘다 | 외부 서버를 부르거나 암호화에 시간이 드는 API 에 한도를 둔다. 메일 앱이 지난 메일을 쉬지 않고 이어 받으므로 한도를 따로 둔다 |
| 메일 | 계정 연결 확인은 보내기 서버에도 로그인해 `imap` 과 `smtp` 를 함께 준다. `success` 와 `error` 는 전처럼 받기 서버의 결과다 | 받기만 되는 설정을 알 수 있게 한다 |
| 메일 | 폴더 하나가 실패한 동기화의 기록에도 다른 폴더에서 저장한 수를 적는다 | 원본은 실패한 기록에 수를 적지 않는다 |
| 메일 | 동기화가 실패한 이유에 DB 의 문장과 값, hub 가 부른 주소, 알아볼 수 없는 응답을 적지 않는다. 기록을 읽을 때도 같은 것을 가리고, DB 오류는 `the messages could not be stored` 로 바꾼다 | 원인을 찾는 데 필요한 것만 남긴다 |
| 메일 | IMAP 서버가 64KB 를 넘는 글을 예고하면 연결을 끊고 실패로 본다. 메일과 첨부를 받을 때만 100MiB 까지 받는다 | IMAP 라이브러리가 예고한 만큼 메모리를 먼저 잡는다 |
| 이력서 | 사이트에는 역할에 `admin` 이 들어 있는 사용자의 web 이력서만 표시한다. 가장 나중에 고친 것이고, 시각이 같으면 id 가 큰 것이다. 하나도 없으면 조회와 `PATCH /api/resume/web` 이 404 다 | 사이트의 주인이 쓴 이력서만 나오게 한다. `admin,editor` 처럼 역할이 여러 개인 관리자도 관리자로 본다 |
| 이력서 | 수정 시각은 `data` 를 보낸 때만 바뀐다. 옛 관리 화면에서 내용을 비우고 저장한 때도 같다 | 사이트가 가장 나중에 고친 이력서를 보이므로, 제목이나 공개 여부만 고친 옛 이력서가 사이트에 나오지 않게 한다 |
| 이력서 | 저장할 때 `revision` 을 보내면 읽은 뒤에 내용이 바뀌었는지 확인하고, 바뀌었으면 409 `RESUME_CONFLICT` 다. `force` 를 보내거나 `revision` 이 없으면 그대로 저장한다 | 다른 곳에서 고친 내용을 덮어쓰지 않게 한다 |
| 이력서 | 없거나 남의 이력서를 고치는 요청은 `data` 가 틀려도 404 다 | 저장된 종류를 알아야 어느 칸이 틀렸는지 알릴 수 있어 이력서를 먼저 찾는다. 전에는 400 이었다 |
| AI | 연결하면 제공자가 준 모델 목록을 함께 저장하고 `modelsFetchedAt` 을 채운다. 이름이 100자를 넘거나 겹치는 모델은 저장하지 않는다 | 연결한 직후에 모델을 고를 수 있게 한다. 원본은 모델을 따로 갱신해야 목록이 나온다 |
| AI | `POST /api/ai/providers` 와 모델 갱신에 사용자마다 분당 30회 한도를 따로 둔다 | 외부 서버를 부르는 요청이다 |
| AI | 모델 목록이나 codex 토큰을 받아 오는 사이에 다시 연결하면 늦게 온 결과(모델, 새 토큰, 거절)를 저장하지 않는다. 그사이 지운 연결의 모델 갱신은 404 다 | 옛 계정의 결과가 새 연결을 덮지 않게 한다 |
| AI | codex 토큰의 갱신은 요청이 끊겨도 저장까지 마친다 | 갱신 토큰은 한 번만 쓸 수 있어, 저장하지 못하면 다시 연결해야 한다 |
| AI, Spotify | DB 가 교착으로 되돌린 연결의 저장을 최대 5번까지 다시 한다. 외부 서버는 다시 부르지 않는다 | 여러 사람이 동시에 처음 연결하면 가끔 실패했다. Spotify 의 인증 코드는 한 번만 쓸 수 있어 처음부터 다시 연결해야 했다 |
| 날씨 | 호출 기록에 예보를 부른 격자(`nx`, `ny`)를 남긴다. 예보를 받지 못한 요청도 남긴다 | 원본은 열을 비워 둔다 |
| 날씨, Spotify | 없거나 본인 것이 아닌 키의 폐기는 404 `NOT_FOUND`, 위젯 토큰의 폐기와 켜기·끄기는 404 `SPOTIFY_WIDGET_TOKEN_NOT_FOUND` 다. 없는 날씨 키의 한도 변경도 404 다. 옛 화면도 찾지 못했다고 알린다 | 원본은 아무것도 바꾸지 않고 성공이라고 답한다 |
| Spotify | 계정을 다시 연결해도 있는 이름을 바꾸지 않는다. `displayName` 에 `null`, 빈 문자열, 공백을 보내면 이름을 비우고, 다음에 연결할 때 Spotify 의 이름을 넣는다 | 사용자가 정한 이름을 지킨다. 원본은 연결할 때마다 Spotify 의 이름으로 덮는다 |
| Spotify | 계정을 지우면 연결에 쓴 로그인 정보(`account` 행)도 지운다. 다른 Spotify 계정이 같은 행을 쓰면 남긴다 | 쓰지 않는 로그인 정보를 남기지 않는다 |
| Spotify | Spotify 가 access token 을 401 로 거절하고 갱신도 `invalid_grant` 로 거절하면 access token 을 지운다. 그 뒤에는 Spotify 를 부르지 않고 502 로 답한다. 만료되기 전에 미리 갱신하다 거절당하면 지우지 않고, 가진 토큰을 끝날 때까지 쓴다 | 끊긴 연결을 계정 목록에 보인다. 응답의 코드와 상태는 전과 같다 |

원본의 문제이지만 응답이 달라지지 않도록 그대로 둔 것: 남의 구글 계정으로 메일 계정을 만들면 500 이다.

첫 표의 마지막 세 가지는 원본의 빌드 설정 문제다. `bun build` 가 빌드 시점의 `NODE_ENV` 를 코드에 박아 넣어 운영에서도 개발용 분기가 켜져 있다.

## 결정

| 항목 | 상태 | 내용 |
| --- | --- | --- |
| 구현 주체 | 전제 | 이번에는 Claude 가 구현한다. 2026-09 `b-hub-rust` 의 "사용자가 직접 학습하며 구현" 합의(ADR-001)와 다르다 |
| 인증 | 사용자 결정 (2026-12-23) | better-auth 소스를 분석해 Rust 로 구현한다. 처음에는 별도 crate 였으나 hub 만 쓰므로 `src/auth` 로 합쳤다 |
| 배포 위치 | 사용자 결정 (2026-12-22) | MySQL 이 있는 Lightsail(서울)에 컨테이너로 함께 둔다. RAM 이 모자라면 사용자가 인스턴스를 올린다 |
| 전환 방식 | 사용자 결정 (2026-12-22) | `api.hyns.dev` 에서 전체를 시험한 뒤 `api.gumyo.net` 을 Lightsail 로 한 번에 옮긴다. 경로별 Vercel rewrite 는 쓰지 않는다 |
| 코드 위치 | 사용자 결정 (2026-12-23) | `B-HS/b-hub` 의 `rust-migration` 브랜치에 올린다 |
| DB 접근 | 사용자 결정 (2026-12-22) | ORM 대신 sqlx. N+1 을 없애고 소유권 확인을 같은 문장에 넣는다 |
| 권한 | 사용자 결정 (2026-12-23) | 역할 기반(RBAC)으로 구현한다. 아래 "권한" 참고 |
| Redis | 쓰지 않음 | 서버가 한 대라서 요청 한도와 캐시를 메모리에 둔다 |
| 입력 검증 | garde | 구조체에 규칙을 붙이고 extractor 가 실행한다 |
| 이미지 렌더링 | takumi | satori 와 같은 방식(요소 트리 + CSS)을 지원하는 Rust 크레이트. 원본 대비 다른 점의 비율은 최대 2.2% 이고 글자 가장자리에서만 난다. 썸네일 한 장에 약 6ms |

### 코드 구조

| 위치 | 역할 |
| --- | --- |
| `src/middleware` | CORS, 보안 헤더, 실패 요청 기록 |
| `src/access.rs` | 역할과 권한의 정의 |
| `src/listing.rs` | 목록의 조건, 정렬, 쪽 나누기. API 와 화면이 함께 쓴다 |
| `src/console.rs` | `gumyo.net` 에 있는 관리 화면의 주소와, 계정을 연결한 뒤 돌아갈 곳 |
| `src/extract` | 가드(`CurrentUser`, `Permitted<자원, 동작>`)와 입력 검증(`ValidJson`). axum extractor 라서 핸들러 인자 순서가 곧 검사 순서다. `flatten` 과 `tag` 를 쓴 형은 틀린 값의 위치를 잃으므로, 두 형을 합친 본문은 `ValidParts`, 종류에 따라 모양이 다른 부분은 `read_part` 로 읽는다 |
| `src/routes` | 경로와 핸들러. 입력을 읽고 도메인 모듈을 부른 뒤 응답 모양으로 바꾼다 |
| `src/pages` | 서버가 그리는 화면. 틀·양식·표는 공용이고 `admin/`, `manage/` 에 화면별 파일이 있다 |
| `src/{ai,blog,calendar,drive,logs,mail,metrics,resume,spotify,trender,weather}` | 도메인 로직과 SQL |
| `src/error.rs` | `AppError`. 변형 이름이 응답의 `error.code` 가 된다 |
| `src/auth` | better-auth 호환 로그인·세션·연결 계정·사용자 관리 |
| `tools/compare` | 원본과 Rust 비교 도구 |

SQL 은 `sqlx::query!` 로 쓰고 컴파일할 때 `database/schema.sql` 로 만든 로컬 DB(`hub_schema`)와 대조한다. 그래서 빌드 전에 `docker compose up -d --wait` 가 필요하다. GitHub Actions 도 같은 DB 를 띄워 빌드하므로 `cargo sqlx prepare` 로 만드는 `.sqlx` 는 쓰지 않는다.

### 권한

- 권한은 자원과 동작의 쌍이다. 핸들러가 `Permitted<resource::Post, action::Write>` 처럼 시그니처에 적고, 없는 조합은 컴파일되지 않는다.
- 역할은 기존 `user.role` 컬럼에 쉼표로 구분해 저장한다(better-auth 형식). DB 스키마는 바꾸지 않았다. 정의에 없는 역할은 아무 권한도 없다.
- 본인 소유의 데이터는 권한이 아니라 SQL 의 소유자 조건으로 지킨다.

| 역할 | 할 수 있는 일 |
| --- | --- |
| `admin` | 전부. 원본의 관리자와 같다 |
| `editor` | 블로그 글, 댓글, 카테고리·태그, 이미지, 사이트 설정, 메시지 |
| `operator` | 로그, 기기 키, metrics, 날씨 키·캐시, trender 의 수집 상태. 사용자의 메일·일정·파일은 볼 수 없다 |
| `user` | 자기 것만. 원본의 일반 사용자와 같다 |

`editor` 와 `operator` 는 새로 정한 역할이고 아직 아무에게도 주지 않았다. 엔드포인트별 표는 `docs/memory/endpoint-permissions.md` 에 있다. trender 의 표는 그 문서의 끝에 따로 있다.

### 자동 검사

`cd tools/compare && bun run check` 가 아래를 차례로 실행한다. 로컬 컨테이너(`docker compose up -d --wait`)와 `cargo build` 가 먼저 필요하다.

| 명령 | 확인하는 것 |
| --- | --- |
| `bun run compare` | 같은 요청에 대한 응답, DB 변경, 외부 요청 |
| `bun run routes` | 원본에 등록된 경로가 Rust 에 모두 있는지 |
| `bun run permissions` | 모든 엔드포인트를 비로그인, 만료된 세션, user, editor, operator, admin 으로 호출한 결과 |
| `bun run ownership` | 로그인한 사용자가 남의 자원을 읽거나 바꾸지 못하는지, 남의 자격으로 외부 요청이 나가지 않는지. 같은 요청이 소유자에게는 통하는지도 확인한다 |
| `bun run browser` | 실제 앱을 빌드해 브라우저로 조작한 결과. 화면, DB, 메일 서버, 밖으로 나간 요청을 함께 본다. 아래 "브라우저 시험" 참고 |
| `bun run consumers` | `bblog`, `Storage`, `Calendar`, `mail` 의 API 함수를 그대로 실행한 결과와 브라우저의 CORS 검사 |

원본에 없는 API 는 `bun run api` 로 시험한다. 원본을 쓰지 않으며 `check` 에 들어 있지 않다. MySQL 컨테이너 `hub-admin-mysql`(포트 23326)과 `cargo build` 가 먼저 필요하고, 다른 DB 는 `HUB_API_MYSQL_CONTAINER` 와 `HUB_API_MYSQL_PORT` 로 정한다. 동시에 돌릴 때는 `HUB_API_SLOT` 에 서로 다른 번호를 준다. 새 경로의 권한과 남의 자원 시험은 `src/endpoints/<도메인>.ts` 에 적은 목록으로 실행한다. 라우터에 있는 경로가 이 목록과 `docs/memory/endpoint-permissions.md` 어디에도 없으면 실패한다. 경로를 읽는 `src/rust-routes.ts` 는 경로를 문자열로 적은 `.route`, `.nest`, `.merge` 만 안다. 로그인한 본인이 쓰는 경로에는 모두 남의 것을 부르는 요청(`foreign`)을 적는다. 매개변수가 없는 목록은 자기 주소와 `status: 200` 을 적으면 관리자의 것이 섞여 나오는지 확인한다. 누구의 것도 보이거나 바꾸지 않는 경로만 `none` 을 적는다. 주인에게는 같은 요청이 통해야 하고, 시험 환경에 없는 서버 때문에 주인도 거절되면 `ownerIsRefused` 에 이유를 적는다. 응답에 `pagination` 이 있는 경로는 `page=0`, `limit=0`, 너무 큰 `limit` 을 거절하는지 자동으로 확인한다. 가짜 저장소는 진짜처럼 동작하고, `useHub` 의 `upstream` 에 `/r2/` 주소의 응답을 적으면 그것을 준다. 저장소가 실패할 때를 이렇게 시험한다. 메일의 API 시험은 `tools/compare/src/api/imap-server.ts` 의 가짜 IMAP 서버와 `smtp.ts` 의 가짜 SMTP 서버를 쓴다. 암호화한 연결은 시험하지 않는다.

### 브라우저 시험

`bun run browser [앱 이름...] [--only=시나리오 이름 일부] [--origin]`. `--origin` 은 같은 시나리오를 원본 서버로 돌린다. 실패를 Rust 탓으로 볼지 앱의 원래 동작으로 볼지 이것으로 가린다.

- 블로그, 캘린더, 저장소, 이력서는 모노레포 `gumyo.net` 의 `apps/*` 를 쓴다. 위치는 `browser/apps.ts` 의 `directory` 와 `workspace` 가 정한다.
- 앱은 커밋된 코드를 `.cache/apps` 에 복사해 `next build` 로 빌드한다. 원본 폴더는 바꾸지 않고 환경 파일은 복사하지 않는다. 새 커밋이 생기면 다시 빌드한다.
- 주소는 운영과 같은 `https://*.gumyo.net` 이다. 이름은 시험용 브라우저와 앱 서버 안에서만 이 컴퓨터를 가리킨다. 앱 서버, hub, 업로드 서버는 운영체제 수준에서 바깥 접속이 막혀 있어 운영 서버에 닿지 않는다.
- 업로드 서버는 b-hub 의 `deploy/upload-server` 를 그대로 실행한다. 메일은 로컬 IMAP 서버와 SMTP 대역을 쓴다. GitHub·Google 로그인 화면은 게이트웨이가 대신한다.
- 콘솔 오류, 실패한 요청, 예상하지 않은 4xx·5xx 가 하나라도 있으면 실패로 본다.
- 실패한 화면은 `.cache/browser/failures` 에 남는다.

시험하지 않은 소비자: `dashboard`(데스크톱 앱)와 ESP32 펌웨어는 브라우저 앱이 아니어서 `compare` 의 metrics·weather·logs 묶음으로만 확인했다. `hn-alert` 가 부르는 `/api/hn` 은 원본에도 없고, `nextjs-portfolio` 는 hub 를 쓰지 않는다. `Banga` 는 만화 사이트를 읽는 화면을 빼고 로그인만 확인했다.

시험 중 찾은 앱 쪽 결함. hub 를 바꿔도 그대로이고, 원본에 연결해도 똑같이 나타난다.

| 앱 | 증상 | 원인 |
| --- | --- | --- |
| Calendar | AI 가 일정을 하나도 모른 채 답한다 | 앱은 25개월을 조회하는데 hub 의 상한은 366일이라 거절된다. 상한 확대는 앱의 문맥 줄이기와 함께 다루기로 보류한 결정이다(b-hub `docs/acknowledge/2026-09-06-consumer-repos-and-compat.md` A-6) |
| Calendar | 한 주에 두 번 있는 반복 일정이 그룹을 숨겨도 하나 남는다 | 같은 주의 반복 일정이 같은 React key 를 쓴다 |
| Banga | 로그아웃이 되지 않는다 | 로그아웃 주소를 링크(GET)로 연다. better-auth 는 POST 만 받는다 |
| Storage | 같은 이름의 폴더를 만들면 이유 대신 "오류가 발생했습니다" 가 나온다 | Next 가 운영에서 서버 액션의 오류 내용을 가린다 |

### 환경변수

값은 배포할 때 사용자가 넣는다. 루트의 `.env.example` 을 `.env` 로 복사해 채우고, 값의 형식과 비웠을 때의 동작은 그 파일의 주석을 따른다. 서버는 `.env` 를 직접 읽지 않으므로 compose 의 `env_file` 이나 `docker run --env-file` 로 넣는다. 이름은 `src/config.rs` 가 읽는 것과 같다. `UPSTREAM_ORIGIN` 은 모든 외부 요청을 가짜 서버로 돌리는 시험용 값이므로 운영에 넣지 않는다. `COOKIE_DOMAIN` 은 새로 생긴 값이다(시험 `.hyns.dev`, 운영 `.gumyo.net`). 로컬이 아니면 비우지 않는다. 비우면 `TRUSTED_ORIGINS` 에 적은 출처가 블로그와 이력서를 관리할 수 있다. `CONSOLE_URL`(관리 화면의 주소), `CALDAV_PUBLIC_URL`(구독 주소의 앞부분), `MAX_UPLOAD_SIZE_BYTES`(업로드 상한, 기본 10GiB)도 새 값이고 모두 비워도 된다. `TRENDER_WEBHOOK_SECRET` 도 새 값이고 시험과 운영에 서로 다른 값을 넣는다. 비우면 수집 요청이 모두 503 이므로 운영에는 반드시 넣는다. 나머지는 원본과 이름이 같아 값을 그대로 옮긴다. 원본에서 선택이던 `BASE_URL` 과 `BETTER_AUTH_SECRET` 은 필수다.

`AI_ENCRYPTION_KEY`, `BASE_URL`, `BETTER_AUTH_SECRET`, `CALDAV_PUBLIC_URL`, `CONSOLE_URL`, `COOKIE_DOMAIN`, `DATABASE_URL`, `DISCORD_WEBHOOK_URL`, `GDRIVE_ROOT_FOLDER_ID`, `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `KMA_API_KEY`, `MAIL_ENCRYPTION_KEY`, `MAX_UPLOAD_SIZE_BYTES`, `MONGODB_URI`, `PORT`, `R2_ACCESS_KEY_ID`, `R2_BUCKET`, `R2_CUSTOME_DOMAIN`, `R2_CUSTOM_DOMAIN`, `R2_END_POINT`, `R2_SECRET_ACCESS_KEY`, `SENTRY_DSN`, `SPOTIFY_CLIENT_ID`, `SPOTIFY_CLIENT_SECRET`, `TRENDER_WEBHOOK_SECRET`, `TRUSTED_ORIGINS`, `UPLOAD_SERVER_SECRET`, `UPLOAD_SERVER_URL`, `UPSTREAM_ORIGIN`

### 배포 구성 (Lightsail)

근거: 서버 점검 기록(비공개), 운영 응답 실측(2026-12-22).

- 서버의 사양과 구성은 공개 저장소에 적지 않는다.
- Rust 서버는 `~/server/compose.yml` 에 컨테이너 하나로 추가하고 `mysql:3306` 에 내부 네트워크로 접속한다.
- 이미지는 서버에서 빌드하지 않는다. 밖에서 `linux/amd64` 로 빌드해 올린다.
- 메모리 실측: 원본은 운영에서 평균 344MB(최대 372MB). Rust 뼈대 시험 서버는 20~28MB, 완성본 추정 30~100MB.
- MongoDB 는 Atlas 에 그대로 둔다.
- 서버에 필요한 프로그램과 설치 여부는 `docs/memory/server-programs.md` 에 적는다. KiCad 는 설치하지 않는다(사용자 결정 2026-12-25).

### 배포 방법

`rust-migration` 에 push 하면 GitHub Actions(`.github/workflows/hub.yml`)가 시험 DB 를 띄워 검사하고 이미지를 만든다. 서버의 secret 이 등록돼 있으면 이어서 배포한다. 문서만 바꾼 push 는 건너뛴다.

nginx 의 `conf.d` 에 `deploy/nginx/hub.conf` 를 둔다. 이 파일은 자동으로 옮기지 않는다.

`HUB_ENV` 는 운영 값이므로 시험 서버에서 달라야 하는 값은 `deploy/compose.yml` 의 `environment` 와 서버의 `database.env` 가 덮어쓴다. `database.env` 가 `hub_test` 를 가리키지 않으면 배포를 멈춘다. 9단계에서 운영으로 전환할 때 이 두 가지를 함께 없앤다.

1. `check` 와 `image` 를 동시에 실행한다. `check` 는 형식 검사, clippy, 단위 테스트이고 `image` 는 릴리스 빌드와 이미지 생성이다. 컴파일에 쓰는 `DATABASE_URL` 은 워크플로에 적힌 시험 DB 주소다. 이미지는 실행 파일만 담고 7일 동안 산출물로 남는다. 릴리스는 `lto = "thin"` 으로 빌드한다. `fat` 보다 요청당 CPU 를 5% 안팎 더 쓰지만 hub 코드만 바꾼 빌드가 절반 이하로 줄었다(코어 4개 기준 291초 → 130초).
2. 둘 다 통과하면 `deploy` 가 이미지를 서버로 보내고 `deploy/activate.sh` 가 컨테이너를 교체한다. DB 를 읽는 주소가 응답하지 않으면 직전 이미지로 되돌리고 실패로 끝난다. 컴파일하는 동안 실행되는 코드가 서버 키를 읽지 못하게 작업을 나눴다.
3. 필요한 secret: `HOST_IP`, `HOST_PORT`, `HOST_CREDENTIAL`(SSH 개인 키), `HOST_KNOWN_HOSTS`(`ssh-keyscan -p <포트> <주소>` 의 결과), `TARGET_ROOT_FOLDER`(서버의 hub 폴더). 없으면 배포를 건너뛴다. 사용자 이름은 변수 `HOST_USER` 로 바꾸고 기본값은 `hs` 다. `HUB_ENV` 에는 운영용 `.env` 전체를 넣는다. 배포할 때마다 서버의 `.env` 로 옮기고, 내용이 달라졌으면 이전 것을 `.env.previous` 로 남긴다.
4. nginx 는 컨테이너 주소를 요청할 때 조회하므로 reload 하지 않아도 되고, hub 가 꺼져 있어도 다른 사이트는 영향을 받지 않는다.

시험용 DB 는 `deploy/prepare-test.sh` 가 만든다. 운영 DB 를 읽어 `hub_test` 로 복사하고, 복사본에서 세션과 외부 계정의 자격증명을 지운 뒤 주소를 `database.env` 에 쓴다. MySQL root 비밀번호를 물으므로 사용자가 실행한다.

Vercel 이 대신 해 주던 일이라 nginx 나 앱에서 맞춰야 하는 것:

- 앱이 지정하지 않은 응답에 붙는 `Cache-Control: public, max-age=0, must-revalidate`
- 응답 압축(현재 br), HTTP/2, 배지 이미지의 CDN 캐시(`CDN-Cache-Control`)
- 신뢰할 수 있는 `x-forwarded-for` (IP 레이트 리밋이 첫 값을 쓴다). nginx 가 외부에서 온 값을 덮어써야 한다
- `api.gumyo.net` TLS 인증서. 현재 서버 인증서는 `*.hyns.dev` 만 포함하므로 시험에는 충분하고, 전환 전에 `api.gumyo.net` 용을 DNS 검증 방식으로 미리 발급한다
- 크론 4개. 원본 인수 문서에는 비활성으로 적혀 있어 실제 상태를 먼저 확인한다
- 원본에 없는 크론 `/api/drive/lifecycle/clean-uploads` 를 더해 하루에 한 번 부른다. 한 번에 500개까지 지운다. 처음 돌리기 전에 `SELECT COUNT(*) FROM cloud_assets WHERE upload_status != 'ready' AND updated_at < NOW() - INTERVAL 1 DAY` 로 지워질 행을 센다
- 무중단 배포와 되돌리기. 지금은 컨테이너를 교체하는 몇 초 동안 502 가 난다

### 배포 전에 운영 DB 에 넣을 스키마 변경

관리 API 가 쓰는 열과 제약이다. `database/schema.sql` 에는 들어 있다. 새 hub 를 올리기 전에 먼저 넣는다. `posts.create_key` 가 없으면 `createKey` 를 보내지 않아도 글을 만들지 못하고, `comments.moderated_at` 이 없으면 댓글 조회, 작성, 숨김이 500 이다. 시험용 `hub_test` 에도 `deploy/prepare-test.sh` 로 복사한 뒤 같은 순서로 넣는다.

1. 운영 DB 를 백업한다.
2. 새 규칙에서 같은 이름이 되는 태그와 카테고리를 찾는다. 두 조회의 결과가 모두 비어야 다음으로 간다.

    ```sql
    SELECT GROUP_CONCAT(tagId ORDER BY tagId) AS ids, GROUP_CONCAT(tag ORDER BY tagId) AS names
    FROM tags GROUP BY tag COLLATE utf8mb4_0900_as_ci HAVING COUNT(*) > 1;
    SELECT GROUP_CONCAT(categoryId ORDER BY categoryId) AS ids, GROUP_CONCAT(category ORDER BY categoryId) AS names
    FROM categories GROUP BY category COLLATE utf8mb4_0900_as_ci HAVING COUNT(*) > 1;
    ```

    나온 것이 있으면 남길 항목을 정해 합친다. 태그는 `post_tags.tagId` 와 `post_drafts.tag_ids` 를, 카테고리는 `posts.categoryId` 와 `post_drafts.category_id` 를 남길 id 로 바꾼 뒤 나머지를 지운다.
3. 새 열을 넣는다.

    ```sql
    ALTER TABLE comments ADD COLUMN moderated_at datetime NULL AFTER isHide;
    ALTER TABLE posts
        ADD COLUMN create_key varchar(36) NULL,
        ADD CONSTRAINT uq_posts_create_key UNIQUE (create_key);
    ```
4. 조합 규칙을 바꾼 뒤에 유일 제약을 건다. 순서가 바뀌면 탁점이나 악센트만 다른 이름이 겹친 것으로 거절된다.

    ```sql
    ALTER TABLE tags MODIFY tag varchar(255) COLLATE utf8mb4_0900_as_ci NOT NULL;
    ALTER TABLE tags ADD CONSTRAINT uq_tags_tag UNIQUE (tag);
    ALTER TABLE categories MODIFY category varchar(255) COLLATE utf8mb4_0900_as_ci NOT NULL;
    ALTER TABLE categories ADD CONSTRAINT uq_categories_category UNIQUE (category);
    ```
5. 새 hub 를 배포한다.

2026-12-25 에 로컬 MySQL 에서 바꾸기 전의 스키마에 이 SQL 을 실행해 지금의 `database/schema.sql` 과 같아지는 것을 확인했다. 운영 DB 에는 아직 실행하지 않았다.

원본으로 되돌릴 때 새 열과 제약은 그대로 두어도 된다. 다만 원본은 `moderated_at` 을 모르므로, 되돌리기 전에 `UPDATE comments SET isHide = TRUE WHERE moderated_at IS NOT NULL` 로 관리자가 숨긴 댓글을 가린다.

### 응답 시간 실측 (2026-12-22, 한국의 사용자 맥에서 health 요청, 연결 재사용 시 첫 바이트)

| 경로 | 시간 |
| --- | --- |
| Lightsail nginx 직접 연결 (`upload` 의 `/health`) | 약 5ms |
| 현재 Vercel (`api.gumyo.net`) | 27~91ms |
| Cloudflare 프록시 경유 Lightsail (`*.hyns.dev` 기본 레코드) | 277~318ms. 로스앤젤레스(LAX)를 거친다 |

사용자 결정(2026-12-22): `api.hyns.dev` 와 `api.gumyo.net` 은 Cloudflare 프록시를 끈 DNS 전용 레코드로 연결한다.

### `api.hyns.dev` 시험 환경의 조건

- 쿠키 도메인이 원본 코드에 `.gumyo.net` 으로 고정돼 있어 `api.hyns.dev` 에서는 브라우저가 로그인 쿠키를 거부한다. Rust 에서는 환경변수로 빼고 시험은 `.hyns.dev`, 운영은 `.gumyo.net` 으로 둔다.
- OAuth 콜백이 `api.hyns.dev` 로 돌아와야 한다. GitHub 시험용 OAuth 앱과 Google 리디렉션 URI 추가는 사용자가 등록한다.
- 쿠키가 `SameSite=Lax` 라서 `*.gumyo.net` 화면에서는 `api.hyns.dev` 로 쿠키가 가지 않는다. 화면까지 시험하려면 프런트도 `*.hyns.dev` 주소로 띄운다.
- DB 는 같은 MySQL 안의 복사본을 쓴다. 운영 DB 에는 전환할 때 연결한다.
- 복사본의 외부 계정 토큰은 비우고 시험용으로 다시 연결한다. AI codex 토큰은 갱신할 때 새 값으로 바뀌므로, 복사본에서 갱신하면 운영 쪽 연결이 끊길 수 있다.
- 메일 동기화, 크론, Discord 알림은 끄고 시작한다.
- 업로드 서버와 CalDAV 프록시는 `api.gumyo.net` 을 가리킨다. 시험용은 hub 주소를 바꾼 별도 컨테이너로 띄운다.

## better-auth 호환 모듈 (`src/auth`)

better-auth 1.7.25 는 MIT 라이선스라 이식할 수 있고, 저작권 고지를 `src/auth/LICENSE` 에 둔다. 권한은 `src/access.rs`, 외부 요청은 `src/outbound.rs`, 날짜 형식은 `src/time.rs` 를 함께 쓴다.

- 호환 대상은 HTTP 응답, 쿠키, DB 행이다. better-auth 전체(29,205줄)가 아니라 b-hub 설정에서 도달하는 부분만 옮긴다. 관련 디렉터리는 약 10,800줄이고 꺼진 기능의 분기도 섞여 있다.
- b-hub 설정: github·google 소셜 로그인, admin 플러그인, 이메일 로그인 꺼짐, 쿠키 캐시 꺼짐, OAuth state 는 DB(`verification`) + 서명 쿠키, 세션 7일·1일마다 갱신, 인스턴스 메모리 레이트 리밋 10초 100회.
- 노출 경로는 45개다. 소비자가 쓰는 6개(`get-session`, `sign-in/social`, `callback/:id`, `sign-out`, `list-accounts`, `update-user`)를 먼저 하고 나머지를 이어서 한다.
- 세션 쿠키: `__Secure-better-auth.session_token`, `Domain=.gumyo.net`, `SameSite=Lax`, 7일, `BETTER_AUTH_SECRET` HMAC 서명.
- 검증: 원본 better-auth 가 만든 쿠키를 Rust 가 읽고, Rust 가 만든 쿠키를 원본이 읽는 교차 테스트를 양방향으로 한다.
- 기존 crate `better-auth` 0.10.0(비공식)과 `better-auth-rs` 0.1.0 은 1.7.25 와의 호환을 확인하지 않았으므로 의존하지 않고 참고만 한다.

## 단계

각 단계는 비교 도구에서 차이 0건 → `api.hyns.dev` 에 배포해 확인하는 순서로 끝낸다. 운영 전환은 9단계에서 한 번에 한다.

### 기반

- [ ] 0. 비교 도구와 배포 실증
    - [x] DB 를 연결하지 않은 서버를 `api.hyns.dev` 에 올려 nginx → 컨테이너 경로 확인: HTTP/2, 압축, 응답 헤더, CORS, 정적 파일, 배지 이미지
    - [ ] `api.hyns.dev` 에 복사본 DB 를 연결하고 로그인 쿠키, 클라이언트 IP, SSE 스트리밍 확인. `deploy/prepare-test.sh` 를 사용자가 서버에서 실행한 뒤 진행한다
    - [x] MySQL 접속 문제. 인증 캐시가 비어 있으면 `caching_sha2_password` 계정으로 접속하지 못했다. sqlx 에 `mysql-rsa` 를 추가해 해결했다(사용자 결정 2026-12-23). 원본의 `mysql2` 와 같은 방식이다. 비교 도구는 시작할 때마다 캐시를 비워 이 경우를 함께 검사한다. 운영 계정의 인증 방식은 확인하지 않았다
    - [x] 배포용 Dockerfile, GitHub Actions, 서버 compose 와 nginx 설정 작성. 아래 "배포 방법" 참고
    - [x] push 하면 `api.hyns.dev` 까지 자동 배포. 2026-12-23 첫 배포 확인(교체 약 10초). 되돌리기는 로컬에서만 시험했다
    - [x] 환경변수 예시 파일 `.env.example`. 필수 값 세 개만 채워 서버가 시작하는 것을 확인했다
    - [ ] 운영 DB 백업. 전환 직전에 새로 만든다
    - [x] 로컬 MySQL·MongoDB·Redis 와 합성 데이터. 운영 데이터는 쓰지 않는다
    - [x] 같은 요청을 원본과 Rust 에 보내 상태·헤더·본문·DB 변경을 비교하는 도구(`cd tools/compare && bun run compare`). 외부 HTTP 요청은 가짜 서버로 돌린다. 원본끼리 비교해 헛차이 0건 확인(`--self`)
    - [x] 원본의 경로 목록 전수 대조(`bun run routes`). `b-hub-rust` 의 기능 문서 123개는 오래돼 쓰지 않았고 따로 대조하지 않았다
- [x] 1. DB 와 설정
    - [x] 환경변수 검증, MySQL 연결 풀, 컴파일 시점 SQL 검사
    - [x] Mongo 연결, 자격증명 복호화(AES-256-GCM + scrypt, v1·v2). 원본이 암호화한 값을 읽는 테스트 포함
- [x] 2. 공통 미들웨어
    - [x] CORS, 보안 헤더, 기본 캐시 헤더, 압축, 실패 요청 기록, 오류 봉투, 404·405 (비교 30건 차이 0건)
    - [x] Discord 알림
    - [x] Sentry. 예상하지 못한 오류(`ERROR` 로그)만 보낸다. 로컬 수집 서버로 전송을 확인했고, 원본의 성능 추적(10% 표본)은 넣지 않았다
- [x] 3. 인증·검증·가드
    - [x] 세션 확인·만료·연장, 관리자 가드, 본문 검증. 카테고리·태그 API 로 확인 (비교 38건 차이 0건)
    - [x] better-auth 의 OAuth 로그인·로그아웃과 계정·세션 경로 (94건)
    - [x] weather·device·metrics·spotify 키, 위젯·구독·업로드 토큰, 크론 시크릿 가드, 레이트 리밋

### API

- [x] 4. health, logs(47건), metrics(42건), weather(42건), resume(32건), API 토큰(10건)
- [x] 5. blog(글 261건, 사이트 68건, 분류 38건), drive(112건), spotify(143건), calendar(ICS·CalDAV, 144건)
- [x] 6. ai(SSE 스트리밍, 149건), mail(Gmail·IMAP·SMTP, 246건)

건수는 비교 항목 수이고 모두 차이 0건이다. 메일은 실제 IMAP 서버(Dovecot 컨테이너)와 SMTP 대역으로 비교했다. 실제 Gmail·네이버 계정으로는 확인하지 않았다.

### 마무리

- [x] 7. 이미지: `/api/badge/image`, `/api/blog/posts/:id/thumbnail` (96건), 드라이브 썸네일
- [x] 8. 화면: 홈, 정책(36건), `/admin`(191건), `/manage`(174건)
- [x] 8-1. 권한과 인증 전수 검사
    - [x] better-auth 관리자 플러그인과 토큰 조회·갱신(117건)
    - [x] 역할별 권한(`src/access.rs`)과 화면의 역할 편집
    - [x] 엔드포인트 428개 × 신분 6가지 검사
    - [x] 남의 자원에 접근하는 요청 108건 검사
- [x] 8-2. 앱 연동 테스트: `bblog`(76), `Storage`(38), `Calendar`(38), `mail`(67). API 함수만 실행하는 시험이다
- [x] 8-3. 브라우저 시험: 앱 8개의 화면을 Rust hub 에 연결해 조작, 시나리오 52개 통과. `bblog` 12, `Storage` 9, `Calendar` 8, `mail` 14, `RESUME` 2, `Rirekisyo` 3, `weather` 2, `Banga` 2
- [x] 8-4. 모노레포 `gumyo.net` 의 앱으로 연동 테스트(219개 동작)와 브라우저 시험(시나리오 52개)을 다시 실행해 모두 통과. 원본 저장소와 비교하면 hub 를 부르는 코드는 import 경로와 코드 정렬만 다르다
- [ ] 9. 전환
    - [ ] `api.gumyo.net` 인증서 발급, 쿠키 도메인·OAuth·DB 를 운영 값으로 교체, 비교 도구 전체 재실행
    - [ ] 운영 DB 백업 → 스키마 변경 → DNS 를 Lightsail 로 변경 → 크론 이전 → 소비자별 확인
    - [ ] Vercel b-hub 는 그대로 두었다가 안정된 뒤 중지(중지 전 사용자 확인). 문제가 생기면 DNS 를 되돌린다. 스키마는 되돌리지 않아도 된다. 숨긴 댓글만 "배포 전에 운영 DB 에 넣을 스키마 변경" 의 마지막 문단대로 처리한다
    - [ ] 다른 외부 앱이 쓰지 않으면 DB 접속 경로 정리

## trender

기사 모음 사이트 trender 가 자기 DB 대신 hub 의 API 를 쓰게 한다. 원본에 없는 기능이다. 2026-12-25 에 API, 수집 webhook, 이전 사용자 연결 도구를 구현했고 아직 어디에도 배포하지 않았다. 테이블 만들기, 환경변수, 데이터 이전, 수집기 등록, 연결 도구의 사용법은 `docs/memory/trender-operations.md` 에 있다. 설계의 이유와 API 전체는 `gumyo.net` 저장소의 `docs/memory/single-app/trender-hub-spec.md` 에 있다.

- 테이블 10개의 이름은 모두 `trender_` 로 시작한다. 이미 있는 DB 에는 `database/schema.sql` 에서 이 이름이 든 문장만 뽑아 실행한다. 시험 서버와 운영 DB 에는 아직 실행하지 않았다.
- 비교할 원본이 없으므로 시험은 `cargo test` 에서 DB 를 쓴다. `src/trender/testing.rs` 가 시험마다 `DATABASE_URL` 의 서버에 `trender_test_<이름>` DB 를 만들어 `schema.sql` 과 `seed.sql` 을 넣고, 라우터를 띄워 요청을 보낸다. 주소가 이 컴퓨터가 아니면 멈춘다. 통과한 시험의 DB 는 지우고, 실패한 시험의 DB 는 다음 실행까지 남는다.
- `trender_` 테이블의 언어, 기업, 리포트 주기는 varchar 다. sqlx 가 enum 에 만들어 주는 `Type` 은 MySQL 의 `enum` 컬럼만 읽으므로 `src/trender/mod.rs` 의 `stored_as_text!` 로 바꿨다. varchar 를 읽을 enum 을 더하면 여기에 넣는다.

- [x] 1. 테이블과 뼈대
    - [x] `schema.sql` 의 테이블과 `seed.sql` 의 합성 데이터
    - [x] 권한 자원 `Trender`. 동작은 읽기뿐이고 `admin` 과 `operator` 가 쓴다
    - [x] `GET /api/trender/sources`, `GET /api/trender/sources/status`
    - [x] DB 를 쓰는 시험의 도우미
- [x] 2. 공개 조회
    - [x] `GET /api/trender/articles`(조건, 커서, 검색), `/articles/{id}`, `/summary`, `/reports`, `/reports/{id}`
    - [x] 검색어가 있는 기사 목록은 IP 마다 분당 30회
    - [x] 기사 목록이 인덱스 순서로 읽는지 실행 계획을 보는 시험. SQL 의 힌트 두 개 중 하나라도 없으면 MySQL 이 언어 하나의 기사를 모두 정렬한다
- [x] 3. 로그인한 사용자의 북마크와 읽음
    - [x] `GET /api/trender/marks`, `GET /api/trender/bookmarks`, 기사와 리포트의 `PUT`·`DELETE .../bookmark`, `PUT /api/trender/articles/{id}/view`. 역할은 보지 않고 로그인만 본다
    - [x] 개인 응답과 `/sources/status` 는 `src/routes/trender/mod.rs` 의 한 묶음에서 `private, no-store` 를 붙인다. 401 응답에도 붙는다
    - [x] 이전 사용자의 이름과 기록이 어떤 조회에도 나오지 않는지 보는 시험
- [x] 4. 수집 webhook
    - [x] `POST /api/trender/ingest`, `POST /api/trender/ingest/check`. 서명을 헤더만으로 확인한 뒤에 본문을 읽는다. `TRENDER_WEBHOOK_SECRET` 이 없으면 503 이다
    - [x] 소스를 찾은 뒤 저장하기 전에 그 소스가 지워지면 404 다. `INSERT IGNORE` 가 FK 오류를 무시하므로 소스의 시각을 고친 행 수로 확인한다
    - [x] 거절한 항목은 `log_events` 에 `TRENDER_ITEMS_REJECTED` 경고로 필드마다의 개수만 남는다
    - [x] 저장은 한 번에 하나씩 한다. 같은 새 글을 두 트랜잭션이 함께 넣으면 순서를 맞춰도 MySQL 이 교착 상태로 하나를 취소한다. 서버를 두 대로 늘리면 다시 정해야 한다
    - [x] 수집기가 응답을 기다리다 연결을 끊어도 시작한 저장은 끝까지 한다(`Background::complete`). 중간에 멈추면 MySQL 이 앞 트랜잭션을 정리하기 전에 다음 저장이 시작돼 교착 상태가 될 수 있다
- [x] 5. 이전 사용자를 hub 계정에 연결하는 명령 `/hub trender-link`
    - [x] 서버에서 `docker exec -it hub /hub trender-link` 로 실행하고 질문에 답한다. 연결, 되돌리기, 목록 보기만 한다. `-it` 없이 실행하면 목록만 나온다
    - [x] 이름이 서버 로그와 Sentry 에 남지 않도록 둘을 켜기 전에 갈라진다. 인자가 없으면 서버를 시작하고, 모르는 인자는 오류로 끝난다
    - [ ] 배포 이미지에서 `docker exec` 로 실행해 본다. 지금까지는 macOS 에서 만든 실행 파일로만 확인했다
- [ ] 6. `tools/compare` 의 권한·소유권 검사에 새 주소를 넣고 `docs/memory/endpoint-permissions.md` 를 다시 만든다. 도구가 경로를 원본에서 읽으므로 새 주소는 따로 적어야 한다. 지금 그 문서의 trender 표는 손으로 적은 것이다. 시드에 trender 를 더한 뒤로 `tools/compare` 를 실행하지 않았으므로 다른 검사도 함께 다시 돌린다
- [ ] 7. 운영 크기의 데이터로 기사 목록의 실행 계획을 다시 본다. 시험은 기사 5,600개로 본다
- [ ] 8. 시험 서버가 운영의 `TRENDER_WEBHOOK_SECRET` 을 쓰지 않게 한다. `HUB_ENV` 에 이 값을 넣기 전에 서버의 `database.env` 에 같은 이름의 빈 줄을 더한다. 자세한 것은 `trender-operations.md` 3절
- [ ] 9. 시험 서버에 배포한다
    - [ ] `hub_test` 에 테이블을 먼저 만든다. `rust-migration` 에 합치면 자동으로 배포된다. CI 도 그 브랜치에서만 돌므로 `feat/trender` 를 push 해도 검사가 실행되지 않는다
    - [ ] `GET /api/trender/sources?lang=ko` 가 200 인지, `/hub trender-link` 가 목록을 보이는지 확인한다
    - [ ] nginx 를 거친 수집 요청을 확인한다. `deploy/nginx/hub.conf` 의 본문 한도는 30MB 라 5MiB 를 막지 않는다
- [ ] 10. `hub_test` 에서 데이터 이전을 처음부터 끝까지 해 본다. 원본에 접속한 적이 없어 행 수, 정렬 규칙, 정해지지 않은 기업 값이 있는지를 모른다
- [ ] 11. 수집기를 만들어 연결한다. `gumyo.net` 쪽의 일이다
- [ ] 12. 9단계의 전환이 안정된 뒤 운영에 적용한다. 테이블 만들기, 데이터 이전, 화면 전환의 순서이고 사용자 확인을 받는다. 그 전에 예전 TypeScript 판의 `db:push` 가 새 테이블을 지우지 않게 막는다
- [ ] 13. 사용자가 이전 사용자를 연결한다. 모두 확인하면 이전 사용자의 이름과 기록을 지운다

2026-12-25 의 검사: `cargo fmt --check` 와 `cargo clippy` 통과, `cargo test` 234개 통과(trender 67개). `trender-operations.md` 의 명령과 SQL 은 문서에서 뽑아 자리표시와 컨테이너 이름만 바꾸고 합성 데이터로 끝까지 실행했다.

## 위험

| 위험 | 대응 |
| --- | --- |
| 검증 규칙이 원본보다 느슨하거나 엄격해질 수 있다 (검증 지점 125곳) | 라우트마다 경계값과 잘못된 입력을 비교 항목에 넣는다. 첫 비교에서 배열 본문을 받아들이는 문제를 이렇게 찾았다 |
| 메일 파싱·IMAP 라이브러리 차이 | 합성 메일 원문 모음으로 `mailparser` 결과와 비교. 실제 발송은 사용자 승인 뒤 본인 계정으로만 |
| 문자열 길이 상한의 의미가 다르다 (원본은 이모지를 2로 센다) | DB 컬럼 길이와 같은 글자 수 기준을 쓴다 |
| 한 번에 전환하므로 놓친 차이가 모든 소비자에게 동시에 나타난다 | 9단계 전에 소비자 10개의 계약 목록(`consumer-contracts.md`)을 전부 비교 도구로 통과시키고, DNS 유효 시간을 짧게 둔다 |
| 메일 검색이 전문 색인 `ft_mail_messages_subject_body` 를 전제로 한다. 원본은 색인이 없으면 `LIKE` 로 돌아간다 | 전환 전에 운영 DB 에 색인이 있는지 확인한다 |
| 메일 동기화와 AI 스트림이 1분을 넘을 수 있다 | nginx `proxy_read_timeout` 을 원본의 함수 제한 시간에 맞춘다 |
| 전환 중 원본이 계속 바뀐다 | 원본 변경 시 해당 경로의 비교를 다시 돌려 차이를 확인 |
