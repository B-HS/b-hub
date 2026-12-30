# trip

작성: 2026-12-26. 방문자, 그림, 커뮤니티의 규칙을 적는다. 앱이 함께 지키는 규칙은 `apps.md` 에 있다.

## 1. 방문자

| 추출기 | 누구 |
| --- | --- |
| `Option<Visitor>` | 비로그인도 되는 주소 |
| `Visitor` | hub 로 로그인한 사람. 프로필이 없어도 된다. 읽기에 쓴다 |
| `TripUser` | 프로필이 있고 지금 버전의 약관과 방침에 동의한 사람. 무엇이든 저장하는 주소에 쓴다. 프로필이 없으면 403 `PROFILE_REQUIRED`, 문서가 바뀐 뒤 동의하지 않았으면 403 `CONSENT_REQUIRED` |
| `TripAdmin` | hub 에서 trip 을 관리하는 사람. 처리한 사람을 프로필로 적으므로 관리자도 프로필이 있어야 한다. 아니면 403 `FORBIDDEN` 이고, 프로필과 동의는 `TripUser` 와 같다 |
| `FromOwnPage` | 화면에서 바로 보낸 요청. Origin 이 없으면 거절한다. 올리기에 쓴다 |

- 모두 공용 `SiteVisitor<Trip>` 위에 있다. 쓰기는 Origin 이 trip 의 주소와 같거나 없을 때만 받고(없는 것은 사이트의 서버가 보낸 것이다), 관리자가 남으로 둘러보는 중이면 거절한다. 라우터에 따로 두는 출처 확인은 없다. **추출기를 쓰지 않는 쓰기 주소를 만들면 출처도 확인되지 않는다.**
- trip 에서 정지된 사람은 trip 에서만 비로그인이다. `get-session` 도 `null` 이다.
- `get-session` 의 `user` 는 이름, 사진, 만든 때를 프로필에서 읽는다. 프로필이 없으면 hub 의 것이고 `hasProfile` 이 `false` 다. `hasAgreed` 는 지금 버전의 두 문서에 모두 동의했는지다.

### 처음 온 사람

`POST /me/welcome` 이 프로필과 동의를 한 트랜잭션에서 만든다. 이름과 사진의 처음 값은 hub 에서 가져온다. 두 번 보내면 앞의 사용자명을 그대로 돌려준다.

**약관의 버전은 `src/trip/welcome.rs` 와 화면이 같은 값을 가져야 한다.** 다르면 아무도 프로필을 만들지 못한다. 화면은 `GET /capabilities` 의 값과 견줄 수 있다. 문서를 고칠 때는 두 곳을 함께 배포한다. 이 값과 글자 수처럼 화면도 아는 한도는 `contract/limits.json` 에 있고, 두 저장소의 시험이 저마다의 상수를 그 파일과 견준다. 화면의 저장소에는 그 복사본이 있다.

### 다시 동의받기

버전을 올리면 전에 동의한 사람도 읽기만 할 수 있다. 화면이 `PUT /me/consent` 로 두 문서의 버전을 보내면 `trip_user_consent` 에 한 줄씩 더하고 다시 쓸 수 있다. 전의 동의는 남는다. 토큰으로 부르는 `/v1` 은 막지 않는다. 사람이 앞에 없어 동의할 수 없기 때문이다.

### 초대

초대는 이메일로 찾는다. 받는 때는 `/me/welcome` 을 마칠 때와 `POST /me/invites/accept` 다. 이메일이 확인되지 않았거나 프로필이 없으면 받지 않고 남긴다. DB 는 악센트가 다른 글자를 같은 것으로 보므로 글자 그대로 한 번 더 견준다.

### 사용자를 지울 때

`src/trip/cleanup.rs` 가 날짜, 여행, 프로필의 순서로 지운다. 나머지는 외래 키로 따라간다. 남의 여행과 글에 남긴 좋아요와 댓글의 수는 다시 센다. 프로필을 먼저 잠그므로 그 사람의 요청이 돌고 있어도 빠지는 행이 없다. 목록은 `FOR SHARE` 로 읽는다. 그냥 읽으면 잠그기 전의 상태가 보일 수 있다. 요청은 글이나 여행을 먼저 잠그므로 교착이 날 수 있고, 그때는 사용자를 지우는 두 주소가 처음부터 다시 한다. 그 사람이 올린 그림은 커밋한 뒤 저장소에서 모두 지운다(`TRIP_DELETE_PICTURES` 가 `true` 일 때만). 남의 여행에 붙인 것도 지워지므로 그 자리의 그림은 보이지 않게 된다.

## 2. 그림

trip 은 자기 버킷(`TRIP_R2_*`)을 쓴다. 값 다섯 가운데 하나라도 비면 올리기는 503 `UPLOAD_NOT_CONFIGURED` 이고 정리는 아무것도 하지 않는다.

- 검사 순서: 용도 → 빈 파일 → 3MB → 브라우저가 말한 형식 → 내용의 형식 → 화소(5천만, 장수를 곱한다) → 한 시간에 30개 → 저장 → 기록. 기록하지 못하면 저장한 것을 지운다.
- 저장은 10초, 지우기는 4초 안에 세 번까지 해 본다. 지우는 동안 그림의 행을 잠그고, 다른 저장은 잠금을 5초까지 기다리기 때문이다.

- 저장소의 답을 기다리는 동안 그림의 행과 접속을 잡고 있다. 그래서 `app_databases.jobs` 의 접속으로 한 번에 하나만 지운다. trip 의 접속을 쓰면 저장소가 느릴 때 모든 주소가 함께 멈춘다.

### 지우기 켜기

지운 파일은 되살릴 수 없다. **`TRIP_DELETE_PICTURES=true` 일 때만 지운다.** 되돌릴 기간에는 비워 둔다. 꺼져 있을 때:

- 저장한 뒤의 정리와 사용자를 지운 뒤의 정리는 키만 로그에 적는다. 앞의 것은 행이 남아 켠 뒤 정기 정리가 지운다. **지운 사용자의 그림은 행이 함께 없어져 정기 정리가 찾지 못한다.** 로그에서 `pictures of a deleted user were kept` 를 찾아 따로 지운다.
- `Trip::purge_pictures` 는 미리 보기와 같고 `isPreview` 가 `true` 다.
- 올린 것을 기록하지 못했을 때 그 파일을 지우는 일은 이 설정과 관계없이 한다.

### 쓰지 않는 그림

`src/trip/purge.rs` 의 `IS_UNUSED` 하나가 정한다. **그림의 주소를 담는 열을 더하면 이 조건에 꼭 더한다.** 빠뜨리면 쓰는 그림이 지워진다. 지금 보는 곳은 예매 첨부의 번호와 주소, 프로필의 사진과 대문, 글의 본문(숨긴 글 포함)이다.

| 언제 | 무엇을 |
| --- | --- |
| 여행이나 예매를 저장하거나 지운 뒤 | 그 여행이 더 보여 주지 않는 그림. 답을 보낸 뒤에 지운다 |
| `Trip::purge_pictures` | 하루가 지났고 아무도 보여 주지 않는 그림을 100개씩. 지우지 못한 것은 행이 남아 다음에 다시 한다 |
| `Trip::preview_picture_purge` | 위의 대상을 모두 적기만 한다. 저장소의 설정이 없어도 된다 |

정기 작업을 켜기 전에 미리 보기의 목록을 원본의 목록과 견준다. 시험 `purges_what_the_original_purges` 는 원본에 같은 자료 52가지를 주고 받은 결과(`tools/compare/golden/trip/unused-uploads.json`)와 견준다. 조건을 바꾸면 `tools/compare/src/apps/trip/golden-uploads.ts` 로 다시 만든다.

### 여행의 목록

`GET /trips` 와 `GET /trips/favorites` 의 여행에는 `isPublic` 이 있다. 원본에는 없던 것이다. 여행을 지운 뒤 공유 화면을 다시 만들지 화면이 이것으로 정한다. 프로그램이 쓰는 `GET /v1/trips` 와 남에게 보이는 목록에는 넣지 않는다. 앞의 것은 `openapi.json` 이 다른 칸이 없다고 약속한다. 그래서 답에 칸을 더하면 `openapi.json` 에도 더한다.

## 3. 커뮤니티

| 주소 | 누가 | 답 |
| --- | --- | --- |
| `GET /home` | 누구나 | `recent`, `posts`(6). 로그인하면 `posts` 가 8이고 `thisWeek`, `thisMonth`, `popular`, `reviews` 가 더 있다. 오늘은 한국의 날짜다 |
| `GET /sitemap` | 누구나 | `boards`, `trips`, `posts`, `profiles`. 2,000개씩. 정지된 사람과 그 글을 뺀다 |
| `GET /boards?preview=`, `/boards/{key}` | 누구나 | `preview` 를 주면 게시판마다 `posts` 가 있다 |
| `GET /posts?board=&q=&page=` | 누구나 | `{ data, pagination }`. 없는 게시판은 404 |
| `GET /posts/{id}`, `/comments`, `/like`, `POST /view` | 누구나 | 쓴 사람이 열거나 같은 사람이 30분 안에 다시 열면 조회 수가 늘지 않는다 |
| `POST /posts`, `PATCH /posts/{id}` | 프로필이 있는 사람, 쓴 사람 | 관리자도 남의 글을 고치지 못한다. `rating`(1~5)은 후기 게시판에서만 저장하고 다른 게시판에서는 버린다. 비면 지운다. 평점이 없는 글의 답에는 칸이 없다 |
| `PATCH /comments/{id}` | 쓴 사람 | 관리자도 남의 댓글을 고치지 못한다. 글이 바뀌면 `updated_at` 을 적고 목록에 `editedAt` 이 생긴다. 다른 일은 `updated_at` 을 바꾸지 않는다 |
| `DELETE /posts/{id}`, `/comments/{id}` | 쓴 사람, 관리자 | `deleted_at` 을 적는다. 글은 지운 사람도 `deleted_by` 에 적는다 |
| `PUT /posts/{id}/accepted-comment` | 질문한 사람 | 남이 쓴 맨 위 댓글만. 이미 채택한 것이면 403 |
| `/profiles/{username}`, `/posts`, `/trips`, `/liked-trips` | 누구나 | `isBanned` 는 관리자에게만 있다 |
| `/me/profile`, `/me/username`, `/me/blocks` | 본인 | 그림의 칸이 없으면 그대로 두고 `null` 이면 지운다 |
| `POST /reports` | 프로필이 있는 사람 | 같은 대상은 한 번만. 대상이 있는지는 보지 않는다 |
| `/admin/reports`, `/admin/posts/{id}/restore`, `/admin/users/{id}/ban` | 관리자 | `?status=handled` 는 처리한 신고를 처리한 순서로 준다. `handledAt` 이 있다 |
| `GET /admin/posts/removed` | 관리자 | 관리자가 신고 없이 지운 글. 쓴 사람이 지운 글과 신고로 숨긴 글은 없다 |

- **본문은 저장된 그대로 준다.** 옛 글에서 이제 받지 않는 그림이나 링크를 빼는 일은 화면이 한다. 저장할 때의 규칙은 `src/trip/post.rs` 의 `TEXT_RULES` 다.
- 볼 수 있는 글은 지우지 않았고 차단한 사람이 쓰지 않은 것이다. 쪽 수가 맞도록 SQL 에서 뺀다. 볼 수 없는 글은 없는 글과 똑같이 404 다.
- 댓글은 SQL 에서 빼지 않고 `project` 가 고른다. 차단한 사람이나 지운 댓글도 답글의 맨 위 댓글을 찾는 데 필요하다.
- 글과 댓글의 번호는 소문자로 바꿔 쓴다. DB 는 대소문자를 가리지 않지만 코드는 가린다.

### 포인트

`trip_point_ledger` 의 행은 사람, 이유, 대상으로 하나뿐이고 점수는 모든 행의 합이다.

| 일 | 바뀌는 것 |
| --- | --- |
| 남의 질문에 맨 위 댓글 | `answer` +2. 질문마다 한 번이고, 댓글을 지워도 남는다 |
| 채택 | `accepted` +10. 전에 거둔 `revoked` 가 있으면 그것을 지운다. 앞에 채택한 댓글에는 `revoked` -10 |
| 채택한 댓글을 지우거나 숨김 | `revoked` -10. 되살려도 채택과 포인트는 돌아오지 않는다 |

잠그는 순서는 신고 → 글 → 댓글이다. 댓글의 수는 글을 잠근 뒤 잠금을 걸고 센다.

### 신고

- **숨기면 대상의 `deleted_at` 과 신고의 `handled_at` 에 같은 시각을 적는다.** 되돌릴 때 이 둘이 같은 것만 되살린다. 쓴 사람이 지웠거나 다른 신고가 먼저 숨긴 것은 그대로 둔다. 한쪽의 시각만 고치면 되살릴 수 없게 된다.
- 숨긴 대상의 `targetLabel` 은 그 신고가 숨긴 것일 때만 준다. 무엇을 되살리는지 알아야 하기 때문이다. 쓴 사람이 지운 것은 `null` 이다.
- 숨김과 되돌리기의 답에 있는 `postId` 는 화면이 다시 만들 글이다. 대상이 바뀌지 않아도 글의 번호가 온다. `null` 은 되돌릴 것이 없었거나 댓글이 없을 때다.
- 정지는 `trip_profile.banned` 이고 신고를 닫는 것과 한 트랜잭션이다. 자기 자신은 정지할 수 없다(400).

### enum 열

실행할 때 만드는 SQL(`query_as`, `QueryBuilder`)은 sqlx 가 만들어 주는 enum 의 `Type` 으로 MySQL 의 `enum` 열을 읽지 못한다. 열의 `NOT NULL` 표시까지 견주기 때문이다. `sqlx::Encode`, `sqlx::Decode` 만 붙이고 `src/trip/board.rs` 의 `enum_column!` 을 쓴다. `query!` 는 그대로 된다.

### 원본과의 비교

`tools/compare/src/apps/trip/cases/trip-community.ts` 가 원본의 함수와 hub 의 주소를 같은 차례로 부른다. 화면이 DB 를 직접 읽던 것은 `origin-reads.ts` 가 주소처럼 묶는다. 자료는 `seed.sql` 뒤에 `seed-visitors.sql`, `seed-community.sql` 을, hub 에는 `hub-seed` 로 시작하는 셋을 잇는다.
