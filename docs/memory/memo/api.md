# 메모의 API

작성: 2026-12-29. 상태: 단계 H1, H2, H2-2, H3 는 만들었고 나머지는 설계안이다. 앞뒤 맥락은 [design.md](./design.md), 표는 [database.md](./database.md) 에 있다.

## 1. 공통

- 주소는 모두 `/api/memo` 아래다. 로그인, CORS, 답의 모양(`success`, `data`, `error`)은 hub 의 다른 도메인과 같다.
- 권한은 로그인이다. 토큰으로 부르면 표의 "토큰" 열에 있는 권한이 더 필요하다. "없음" 은 토큰으로 부를 수 없다는 뜻이다. 페이지를 다루는 주소는 그 페이지에서의 역할도 본다.
- 만드는 요청의 `id` 는 화면이 만든 UUID 다. 이미 있으면 내 것이고 내용이 같을 때 200 으로 그것을 준다. 남의 것이면 409 `MEMO_ID_TAKEN` 이다.
- 고치는 요청은 있는 칸만 바꾼다. `null` 은 비우기다(`Patch<T>`).
- 목록은 커서로 넘긴다. `?cursor=&limit=` 이고 `limit` 은 100 까지다. 답은 `{ items, nextCursor }` 다. 실시간으로 바뀌는 목록이라 쪽 번호를 쓰면 빠지거나 겹친다. 관리 화면의 목록만 hub 의 `Page` 를 쓴다. `nextCursor` 는 시각과 id 를 함께 담아서, 같은 시각의 줄이 쪽의 경계에 걸려도 빠지지 않는다. 안의 모양은 바뀔 수 있으므로 앱은 받은 그대로 돌려보내기만 한다.
- 바뀐 항목을 주는 답에는 공간의 새 번호 `seq` 가 있다. 화면은 이 번호까지는 이미 가졌다고 안다.
- "단계" 는 `design.md` 15절의 PR 번호다. 배포, 이력, 웹훅, AI, 알림의 동작은 [features.md](./features.md) 에 있다.

## 2. 주소

### 동기화

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /bootstrap` | 공간, 폴더의 나무, 최근 페이지 200개, 개수(`counts`: `pages`, `trash`, 만료된 `expired`), 태그, 설정. 처음 화면을 빨리 그리기 위한 것이다. 공간이 없으면 만든다 | read | H1 |
| `GET /changes?cursor=&limit=` | 커서 뒤에 바뀐 것과 지운 것. 커서가 없으면 처음부터 모두. `limit` 은 500 까지 | read | H1 |
| `POST /mutations` | 바꾸기 100개까지를 순서대로. 하나의 트랜잭션 | 바꾸기마다 | H1 |
| `GET /events` | 실시간 알림(SSE). `?pages=` 로 본문까지 받을 페이지를 20개까지 정한다. `?clientId=` 는 이 탭의 이름 | 없음 | H3 |
| `POST /presence` | 지금 보는 페이지와 커서의 자리 | 없음 | H3 |
| `GET /settings`, `PATCH /settings` | 기본 정렬, 새 메모의 첫 줄 모양, 체크한 항목 내리기 등 | read, write | H5 |

### 페이지와 폴더

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /pages?parentId=&view=` | 목록. `parentId` 를 주면 그 바로 아래를 정한 순서대로 준다. 스마트 폴더면 조건에 맞는 메모다. 아니면 `view` 의 것을 준다. `all`(고친 순서), `favorite`(정한 순서), `recent`(연 순서), `trash`(만료일이 지나지 않은 것). `archived`(보관한 것), `templates`(데이터베이스 밖의 템플릿), `shared`(공유한 것과 공유받은 것) | read | H1 |
| `POST /pages` | 만들기. `id`, `kind`, `parentId`, `position`, `title`, `icon`, `cover`, `style`, 스마트 폴더의 `filter`, 행의 `sourceId` 와 `values`, 템플릿의 `isTemplate`, 쓴 곳과 시각(`origin`). `markdown` 을 주면 본문까지(H2-2부터), `templateId` 는 H10 부터. `parentId` 가 없으면 기본 폴더에, `null` 이면 맨 위에 둔다 | write | H1 |
| `GET /pages/{id}` | 하나. 경로(`path`), 바로 아래의 수(`childCount`), 페이지에 적힌 사람들(`people`)까지. 남의 것이면 `share`(내 역할과 주인)도 | read | H1 |
| `PATCH /pages/{id}` | 제목, 아이콘, 커버, 모양, 고정, 읽기 전용, 스마트 폴더의 조건, 템플릿인지(`isTemplate`), 담당(`ownerId`), 확인(`verification`), 쓴 곳과 시각(`origin`) | write | H1 |
| `POST /pages/{id}/move` | `parentId`, `position`. 데이터베이스로 옮기면 `sourceId` | write | H1 |
| `POST /pages/{id}/duplicate` | 하위까지 복제. 공유는 따라가지 않는다 | write | H2-2 |
| `POST /pages/{id}/trash`, `/restore` | 휴지통으로, 되돌리기 | delete, write | H1 |
| `DELETE /pages/{id}` | 휴지통에 넣은 것을 하위까지 완전히 지우기. 함께 딸려 간 하위만 따로 지울 수는 없다(409 `MEMO_NOT_IN_TRASH`). 답은 `{ "pageCount" }` | 없음 | H6 |
| `DELETE /trash` | 휴지통 비우기. 만료되어 보이지 않는 것까지 지우고 첨부의 용량을 돌려준다. 답은 같다 | 없음 | H6 |
| `POST /pages/{id}/archive`, `/unarchive` | 보관과 되돌리기. 폴더를 보관하면 안의 것도 목록과 검색에서 빠진다. 읽기, 링크, `parentId` 로 여는 목록은 그대로 된다 | write | H6 |
| `POST /pages/{id}/convert` | 폴더를 스마트 폴더로. `{ "tag": "요리" }` 를 보내면 안의 메모는 그 태그를 받고 기본 폴더로 간다. 되돌릴 수 없다. 안에 폴더가 있으면 409. `{ "kind": "database" }` 를 보내면 데이터베이스로 바꾼다 | write | H5, H7 |
| `PUT /pages/{id}/state` | `favoritePosition`(즐겨찾기의 자리, `null` 이면 빼기), `isVisited`(지금 열었다), `notify`(`all`, `replies`, `mentions`, `none`, 기본값으로 되돌리려면 `null`). 나에게만 | write | H5 |
| `POST /pages/query` | 글, 조건, 정렬로 찾기. `text`, `filter`, `sorts`, `timeZone`, `limit`, `cursor`. 스마트 폴더의 미리 보기도 이것이다 | read | H5 |
| `POST /quick-notes` | 빠른 메모. 설정이나 `isContinued` 에 따라 마지막 것을 이어 쓰거나 새로 만든다. `text`(마크다운), `url`, `title`. 답은 `{ "page", "isNew" }` | write | H5 |
| `GET /quick-notes/lookup?url=` | 이 주소를 담은 빠른 메모 | read | H5 |

#### 아이콘

메모, 폴더, 데이터베이스, 소스, 보기의 `icon` 은 셋 가운데 하나다. 없으면 `null` 이다.

```json
{ "type": "emoji", "value": "🛒" }
{ "type": "symbol", "name": "star", "color": "blue" }
{ "type": "picture", "data": "data:image/webp;base64,..." }
```

- `picture` 는 내가 고른 그림이다. 첨부로 올리지 않고 **그림의 내용을 아이콘에 그대로 담는다.** `data` 를 `img` 의 주소로 쓰면 된다. 페이지를 볼 수 있는 사람이면 아이콘도 보이고, 목록이 페이지마다 그림을 따로 받지 않는다. 오프라인, 공유, 배포, 복제에서도 그대로 된다. 저장소의 용량에 넣지 않는다.
- PNG, JPEG, WebP 이고 8 KiB 까지, 가로와 세로가 128px 까지다. 화면이 줄여서 보낸다. 넘거나 적힌 종류와 내용이 다르면 400 이다. SVG 와 GIF 는 받지 않는다.
- 전에 쓴 그림을 다시 고르게 하려면 화면이 받아 둔 페이지의 아이콘에서 모은다. hub 에 따로 목록이 없다.

#### 지도의 토큰

`GET /maps/token` 은 `{ "token": "eyJ..." }` 를 준다. 브라우저가 MapKit JS 로 Apple 에 바로 물을 때 쓰는 값이고, 지도와 장소 찾기의 요청은 hub 를 거치지 않는다. 관리자의 로그인한 세션만 받는다. 관리자가 아니면 403 `MEMO_NOT_ALLOWED` 이고, API 토큰으로는 부를 수 없다. 환경변수 `APPLE_MAPS_TOKEN` 이 비어 있으면 `token` 이 `null` 이다. `no-store` 로 보낸다.

#### 그때의 날씨

`POST /weather` 에 `{ "latitude": 37.571, "longitude": 126.977, "at": "2026-12-31T00:55:00Z" }` 를 보내면 그곳의 그때 날씨를 준다. 위치가 주소와 접근 기록에 남지 않게 GET 이 아니라 POST 다. `at` 이 없으면 지금이다.

```json
{ "at": "2026-12-31T00:55:00Z", "condition": "MostlyClear", "temperature": -3.2, "isDaylight": true }
```

- 관리자의 로그인한 세션만 받는다. 관리자가 아니면 403 `MEMO_NOT_ALLOWED` 다.
- `condition` 은 WeatherKit 의 `conditionCode` 그대로고, `temperature` 는 섭씨다. `isDaylight` 는 Apple 이 주지 않으면 `null` 이다.
- 앞날을 물으면 400, 자료가 없는 때면 404 `MEMO_WEATHER_MISSING` 이다. 환경변수 `APPLE_*` 가 비었거나 Apple 이 답하지 않으면 503 `SERVICE_UNAVAILABLE` 이다. 화면은 날씨 자리를 비워 두면 된다.
- 날씨는 어디에도 저장하지 않는다. Apple 의 약관이 막는다. 볼 때마다 묻고, 소수 둘째 자리로 줄인 좌표와 한 시간마다 하나씩 10분 동안만 메모리에 둔다. 같은 까닭으로 화면도 받은 날씨를 저장하지 않고, 보이는 곳에 Apple Weather 표시와 출처 링크를 단다.
- 좌표는 기록하지 않는다. 한 사람이 1분에 30번까지다.

#### 앱을 내려받는 곳

iPhone 과 Mac 의 앱은 스토어에 올리지 않고 여기서 받는다. 파일은 hub 를 지나지 않고 R2 와 직접 오간다.

| 주소 | 하는 일 | 토큰 |
| --- | --- | --- |
| `POST /app/builds` | 새 버전을 올릴 주소. 201 | `all:memo:release` |
| `POST /app/builds/{platform}/{build}/done` | 다 올렸다고 알리기. 이때부터 새 버전이다 | `all:memo:release` |
| `GET /app/builds` | 플랫폼마다 지금 버전. 관리자만 | 없음 |
| `POST /app/builds/{platform}/link` | 한 시간 동안만 되는 주소. 관리자만 | 없음 |
| `GET /app/manifest/{name}` | iPhone 이 설치하면서 묻는 목록(plist). 로그인하지 않는다 | |

```json
{ "platform": "ios", "version": "1.0.0", "build": 12, "size": 34000000, "fileName": "Memo.ipa" }
{ "uploadUrl": "https://..." }
```

```json
[{ "platform": "ios", "version": "1.0.0", "build": 12, "size": 34000000, "createdAt": "2026-12-31T02:30:00.000Z" }]
{ "url": "itms-services://?action=download-manifest&url=...", "expiresAt": "2026-12-31T03:30:00.000Z" }
```

- `platform` 은 `ios` 나 `macos` 다. `version` 은 `1.0.0` 처럼 숫자와 점이고, `build` 는 늘 앞의 것보다 커야 한다. 같거나 작으면 409 `MEMO_APP_BUILD_EXISTS` 다.
- `fileName` 은 Mac 에서 저장되는 이름이고 없어도 된다. 없으면 `Memo-1.0.0.zip` 이다. dmg 를 올리면 이름을 함께 보낸다.
- `uploadUrl` 에 파일을 `PUT` 으로 보낸다(`curl -T Memo.ipa "$url"`). 15분 동안 되고 200 MB 까지다. 다 보낸 뒤 `done` 을 부른다. 크기가 `size` 와 다르면 409 `MEMO_APP_BUILD_INCOMPLETE` 이고, 다시 보내면 된다.
- 지금 버전과 그 앞의 것 하나만 남기고 파일을 지운다. 끝내지 않은 것은 다음 버전을 올릴 때 지운다.
- `macos` 의 `url` 은 파일을 바로 받는 주소다. `ios` 의 `url` 을 등록한 iPhone 의 Safari 에서 열면 설치를 묻는다. hub 가 다시 뜨면 앞서 만든 iPhone 의 주소는 되지 않으니 새로 받는다.
- 파일의 키는 짐작할 수 없고, 어느 답에도 그대로 나오지 않는다. 없는 버전이나 끝난 주소는 404 `MEMO_APP_BUILD_NOT_FOUND` 다.

#### 만든 사람, 담당, 확인

페이지마다 `createdBy` 와 `updatedBy` 가 있다. 만든 사람과 마지막으로 고친 사람의 id 이고, 계정이 없어졌으면 `null` 이다. `ownerId` 는 이 페이지를 맡은 사람, `verification` 은 `{ "until", "by", "at" }` 이다. 처음에는 둘 다 `null` 이다. 이름과 사진은 `GET /pages/{id}` 의 `people`(`[{ "id", "name", "image" }]`)에 있다.

```json
{ "ownerId": "user-1", "verification": { "until": "2027-06-01" } }
```

- `PATCH /pages/{id}` 나 `/mutations` 의 `page.update` 로 보낸다. `null` 이면 비운다. 고친 시각(`updatedAt`)은 그대로다.
- 담당은 공간의 주인이나 그 페이지를 함께 보는 사람만 된다. 아니면 404 `MEMO_MEMBER_NOT_FOUND` 다.
- 확인은 보낸 사람(`by`)과 시각(`at`)을 hub 가 적는다. 기한은 날(`2027-06-01`)이나 시각이고, 없으면 `null` 이다. 지난 기한은 화면이 견준다.
- 복제한 페이지에는 담당과 확인이 따라가지 않는다.

#### 쓴 곳과 시각

페이지의 `origin` 은 메모를 어디서 언제 썼는지다. 처음에는 `null` 이다. **공간의 주인에게만 보이고, 관리자만 적을 수 있다.** 위치를 쓰는 기능은 관리자에게만 연다(사용자 결정 2026-12-31). 두 모양 가운데 하나다.

```json
{ "at": "2026-12-31T00:55:00.000Z", "latitude": 37.571, "longitude": 126.977, "name": "회사" }
{ "at": "2026-12-31T00:55:00.000Z", "placeId": "I521E602783BA9605", "name": "서울역" }
```

- 첫째는 기기가 알려 준 위치다. hub 가 소수 셋째 자리(약 100m)로 줄여 적는다. 둘째는 Apple 지도에서 고른 곳이고 장소 번호만 적는다. 둘을 섞거나 둘 다 없으면 400 이다.
- `at` 은 꼭 있다. `name` 은 사용자가 적은 말이고 200자까지, 없어도 된다. 없는 칸은 답에도 없다.
- **날씨, 주소, Apple 이 돌려준 이름은 받지 않는다.** Apple 의 개발자 계약이 오래 저장하지 못하게 한다. 정해지지 않은 칸을 보내면 400 이다. 화면은 그때의 날씨를 볼 때마다 다시 묻는다.
- `POST /pages`, `PATCH /pages/{id}`, `/mutations` 의 `page.create` 와 `page.update` 로 보낸다. `null` 이면 비운다. 고친 시각(`updatedAt`)은 그대로이고, 다른 기기에는 `/changes` 로 간다.
- 관리자가 아니면 403 `MEMO_NOT_ALLOWED` 다. `null` 은 누구나 보낼 수 있다. `/mutations` 에서는 그 바꾸기 하나만 거절된다.
- 남의 공간에서는 늘 `null` 로 보인다. 남의 메모를 고치면서 보내면 `null` 이라도 403 이다. 남의 폴더에 새 메모를 만들면서 보내면 메모는 만들고 `origin` 만 버린다. 쓴 사람이 어디 있었는지 폴더의 주인이 알게 되기 때문이다.
- 메모를 잠그면 비운다. 잠긴 메모에 적으면 409 `MEMO_PAGE_LOCKED` 다.
- 복제한 페이지와 템플릿으로 만든 페이지에는 따라가지 않는다. 템플릿으로 만들면서 함께 보낸 것은 적힌다. 배포한 페이지, 웹훅, 검색의 발췌, AI 에게 보내는 글, MCP 의 답에도 없다. 내 것을 내보내면(`/pages/export`) 페이지와 함께 나온다.

### 연결

페이지를 hub 의 다른 것과 잇는다. 캘린더의 일정, 메일, trend 의 기사, 저장소의 파일, 블로그의 글이다. 원본은 그곳에 그대로 있고 메모에는 무엇과 이었는지만 남는다.

| 주소 | 하는 일 |
| --- | --- |
| `GET /calendar` | 캘린더를 함께 쓰는지. `{ "state": "on", "timeZone": "Asia/Seoul" }` |
| `GET /pages/{id}/connections` | 이 페이지에 내가 이은 것. 이은 순서다 |
| `POST /pages/{id}/connections` | 잇기. 201 |
| `DELETE /connections/{id}` | 연결만 지운다. 204 |
| `POST /connections/query` | 일정, 메일 같은 것에 이어진 메모 찾기 |
| `POST /clips` | 메일, 기사, 파일, 일정으로 새 메모를 만들고 잇기. 201 |
| `POST /pages/{id}/blog-draft` | 메모를 블로그의 초안으로 보내기. 블로그의 글을 쓸 수 있는 사람만 |

```json
{ "id": "7c21...", "kind": "event", "uid": "5d0e...@hub", "occurrenceDate": "2027-01-05" }
```

```json
{
  "id": "7c21...", "pageId": "6a1f...", "kind": "event", "uid": "5d0e...@hub", "occurrenceDate": "2027-01-05",
  "title": "주간 회의",
  "detail": {
    "startDate": "2027-01-05", "endDate": "2027-01-05", "startTime": "10:00", "endTime": "11:00",
    "isAllDay": false, "isRecurring": true, "location": "3층", "color": null, "groupId": "g1..."
  },
  "createdAt": "2026-12-30T00:00:00.000Z"
}
```

- **이은 사람에게만 보인다.** 함께 보는 메모에서도 다른 사람의 연결은 나오지 않고, 있다는 것도 알리지 않는다. 배포한 페이지, 복제, 내보내기, 웹훅에도 없다.
- `state` 는 `on`, `off`, `ask` 다. 일정을 만든 적이 없고 다른 앱에서 구독하지도 않으면 `ask` 이고, 화면이 쓸지 물은 뒤 `PATCH /settings` 에 `{ "showsCalendar": true }` 나 `false` 를 보낸다. 쓴 적이 있으면 묻지 않고 `on` 이다. 사람이 고른 것이 늘 먼저다.
- `occurrenceDate` 는 반복하는 일정의 한 회차가 시작하는 날이다. 없으면 일정 전체다. 반복하지 않는 일정에 보내면 버린다. 그날 시작하는 회차가 없으면 404 `CALENDAR_EVENT_NOT_FOUND` 다.
- 같은 것을 다시 이으면 처음의 연결을 준다. 한 페이지에 한 사람이 200개까지다.
- 원본이 지워지거나 볼 수 없게 되면 `detail` 이 `null` 이고 `title` 은 이을 때의 이름이다.
- 회차 하나나 어느 날부터의 회차를 고치면 캘린더가 새 일정으로 나눈다. 연결은 저절로 따라간다. 일정 전체에 이은 것은 나뉜 두 일정에 모두 남는다.
- `POST /connections/query` 의 본문은 `{ "kind": "event", "targets": ["<uid>"] }` 이고 500개까지다. 일정이 아니면 `targets` 에 번호를 글자로 적는다. 답은 `[{ "id", "kind", "uid", "occurrenceDate", "page": { "id", "title", "icon" } }]` 다. 휴지통의 메모는 나오지 않는다.
- 토큰으로는 할 수 없다. 메모의 권한만 받은 프로그램이 일정과 메일을 읽게 되기 때문이다.

무엇과 잇는지는 `kind` 로 정한다. 보낼 때와 받을 때가 같다.

| `kind` | 가리키는 값 | `detail` | 없을 때 |
| --- | --- | --- | --- |
| `event` | `uid`, `occurrenceDate` | 위의 예 | 404 `CALENDAR_EVENT_NOT_FOUND` |
| `mail` | `messageId` | `accountId`, `threadId`, `from`(`name`, `address`), `snippet`, `isRead`, `hasAttachments`, `receivedAt` | 404 `MAIL_MESSAGE_NOT_FOUND` |
| `article` | `articleId` | `url`, `sourceValue`, `publishedAt` | 404 `TRENDER_ARTICLE_NOT_FOUND` |
| `file` | `assetId` | `mimeType`, `type`, `sizeBytes`, `folderId`, `thumbnail` | 404 `DRIVE_ASSET_NOT_FOUND` |
| `post` | `postId` | `status`(`draft`, `scheduled`, `published`), `publishedAt`, `updatedAt` | 직접 잇지 못한다. 400 |

- 메일의 제목은 연결에만 있고, 연결은 이은 사람만 본다. 메일함을 다시 받아 번호가 바뀌어도 메일의 `Message-ID` 로 찾아 저절로 잇는다.
- 저장소의 파일은 복사하지 않는다. 저장소에서 지우면 메모에서도 열리지 않는다. 함께 보는 사람에게 파일을 주려면 본문에 첨부한다.

#### 새 메모로 만들기

```json
{
  "page": { "id": "6a1f...", "parentId": null, "title": "" },
  "target": { "kind": "mail", "messageId": 120 },
  "includesText": false,
  "isTask": true
}
```

- `page` 는 `POST /pages` 의 본문과 같다. 제목을 비우면 원본의 이름이 된다. 답은 `{ "page": {...}, "connection": {...} }` 다. 같은 `page.id` 로 다시 보내면 같은 답이다.
- `isTask` 면 본문이 할 일 하나로 시작한다.
- 새 메모의 제목은 메모의 것이다. 함께 보는 페이지 아래에 만들면 그 사람들에게 보인다. 메일을 그런 곳에 만들 때는 화면이 먼저 알린다.
- 메일은 제목과 연결만 남는다. `includesText` 를 켤 때만 메일의 글을 인용으로 20,000자까지 옮긴다. **옮긴 글은 메모의 본문이라 메모를 함께 보는 사람에게 보인다.** 화면이 켜기 전에 이것을 알린다. 첨부 파일은 옮기지 않는다.
- 기사는 글의 앞 2,000자를 인용으로 넣고 원문의 주소를 붙인다. 찾기와 AI 질문이 이 글을 쓴다. `includesText` 와 상관없다.

#### 블로그의 초안으로 보내기

```json
{ "id": "7c21...", "overwrites": false, "isNew": false }
```

답은 아래와 같다.

```json
{ "connection": {...}, "missingFileCount": 1, "missingFiles": [{ "name": "발표.key", "reason": "tooLarge" }] }
```

- **공개하지 않는다.** 메모 앱과 hub 의 관리 화면에서만 부를 수 있다. 블로그의 글을 쓸 수 있는 권한(admin, editor)이 없으면 403 이다. 자기 공간의 메모만 보낸다. 남의 메모면 403 `MEMO_NOT_ALLOWED` 다.
- 처음이면 초안을 하나 만들고 잇는다. 다시 보내면 같은 글을 고친다. 이미 공개한 글이면 독자가 보는 글은 그대로 두고 블로그의 고치던 글로만 넣는다. 공개를 예약한 글은 409 `BLOG_POST_CONFLICT` 다. 아무도 다시 보지 않고 나가기 때문이다.
- 지난번에 보낸 뒤 블로그에서 글을 고쳤으면 409 `BLOG_POST_CONFLICT` 다. 사용자에게 묻고 `overwrites` 를 켜서 다시 보낸다. `isNew` 면 새 초안을 만든다.
- 그림과 첨부도 함께 간다. 그림은 블로그에서 올린 것처럼 WebP 로 바꾸고 크기를 줄인다. 이때 찍은 곳과 때 같은 정보가 빠진다. 첨부는 누구나 받을 수 있는 사본을 하나 만들고 글에는 링크로 넣는다.
- **메모의 파일은 그대로 비공개다.** 누구나 열 수 있게 되는 것은 보낸 메모에 보이는 파일의 사본뿐이다. 하위 페이지와 댓글의 파일은 사본도 만들지 않는다.
- 사본은 보관함의 용량을 쓰지 않는다. 같은 파일을 다시 보내면 전에 만든 사본을 쓴다. 사본은 메모의 것이 아니라서 메모나 첨부를 지워도 블로그의 그림은 남는다.
- 가지 못한 파일은 글에서 빠지고 `missingFiles` 에 이름과 까닭이 나온다. 글은 그대로 보내진다. `missingFileCount` 는 그 수다.

| `reason` | 뜻 |
| --- | --- |
| `noContent` | 아직 다 올라오지 않았거나 내용이 없다 |
| `tooLarge` | 그림이 20MB 를 넘거나, 느린 저장소에만 있는 큰 파일이다 |
| `unreadable` | 그림을 바꿀 수 없다. HEIC 나 SVG, 깨진 그림이다 |

- 그림이 많으면 503 과 `Retry-After` 가 온다. 그때까지 바꾼 그림은 남아 있으니 같은 요청을 다시 보내면 이어서 한다.
- 댓글과 다른 메모로 가는 링크는 빠진다.

일정을 보고 만들고 고치는 것은 캘린더의 주소를 그대로 쓴다. 따로 만들지 않아야 캘린더 앱과 늘 같다.

| 주소 | 하는 일 |
| --- | --- |
| `GET /api/calendar/events/range?startDate=&endDate=` | 기간의 일정. 반복은 회차마다 하나씩이고 `occurrenceDate` 가 있다. 366일까지 |
| `GET /api/calendar/events/detail/{uid}` | 일정 하나 |
| `POST /api/calendar/events/create` | 만들기. `title`, `startDate`, `endDate`, `startTime`, `endTime`, `isAllDay`, `rrule`, `groupId` 등 |
| `PATCH /api/calendar/events/{uid}` | 고치기. 반복이면 `scope`(`one`, `following`, `all`)와 `occurrenceDate`. 나뉘면 답의 `uid` 가 새것이다 |
| `DELETE /api/calendar/events/{uid}?scope=&occurrenceDate=` | 지우기 |
| `GET /api/calendar/groups` | 캘린더의 묶음과 색 |

일정의 날짜와 시각은 `timeZone`(계정의 시간대)의 시계에 보이는 그대로다. 메모의 날짜는 저마다 시간대가 있으므로 함께 그릴 때 화면이 맞춘다. 연결되지 않은 동안에는 받아 둔 일정을 보기만 한다.

### 본문

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /pages/{id}/document?stateVector=` | 본문. 가진 것(base64url)을 알려 주면 없는 조각만 준다. 4,096자를 넘으면 빼고 부르고 모두 받는다 | 없음 | H2 |
| `POST /pages/{id}/document/updates` | 조각 더하기. `id`, `schemaVersion`, `update` | 없음 | H2 |
| `PUT /pages/{id}/document` | 잠긴 본문을 통째로. `If-Match` 에 읽은 `revision` | 없음 | H13 |
| `GET /pages/{id}/blocks` | 블록 읽기. 순서대로 `id`, `parentId`, `type`, `text`, `isChecked`, `props` | read | H2 |
| `POST /pages/{id}/blocks` | 끼워 넣기(`start`, `end`, `after`, `heading`) | write | H2-2 |
| `PATCH /pages/{id}/blocks/{blockId}`, `DELETE` | 글, 체크, 통째로 바꾸기, 지우기 | write | H2-2 |
| `POST /pages/{id}/blocks/{blockId}/convert` | 표나 목록을 데이터베이스로. `{ "kind": "database", "id", "title" }` | write | H8-2 |
| `POST /pages/{id}/blocks/move` | 다른 페이지로 옮기기. 두 문서를 한 트랜잭션에서 고친다 | write | H2-2 |
| `GET /pages/{id}/markdown` | 마크다운으로 읽기. 제목은 넣지 않는다 | read | H2 |
| `PUT /pages/{id}/markdown`, `PATCH` | 마크다운으로 바꾸기, 덧붙이기나 찾아 바꾸기 | write | H2-2 |
| `GET /pages/{id}/backlinks` | 이 페이지를 가리키는 곳 200개까지. 페이지, 블록, 그 블록의 글. 볼 수 있는 것만 | read | H2 |
| `GET /link-preview?url=` | 북마크의 제목, 설명, 사이트 이름, 그림과 아이콘의 주소 | 없음 | H4 |

```json
{ "id": "0d6b...", "schemaVersion": 4, "update": "AQHKq..." }
```

답은 문서의 새 번호 `revision` 과 공간의 번호 `seq` 다. 같은 `id` 를 다시 보내면 지금의 번호를 준다. 이미 문서에 있는 것이면 `id` 가 달라도 저장하지 않고 지금의 번호를 준다. `GET document` 의 답은 `revision`, `schemaVersion`, `update`, `stateVector`(둘 다 base64)다. 아직 아무도 쓰지 않은 페이지는 `revision` 이 0인 빈 문서다.

`schemaVersion` 은 그 편집기가 아는 `contract/memo/schema.json` 의 버전이다. 문서의 것보다 낮으면 409 `MEMO_CLIENT_OUTDATED` 다. 버전 3은 지도 블록과 글의 방향을, 버전 4는 지도 블록의 `placeId` 를 더했다.

| 더한 것 | 속성 |
| --- | --- |
| `map` 블록 | `latitude`, `longitude`(숫자)나 `placeId`(Apple 의 장소 번호) 하나, 그리고 `zoom`, `name`, `height`. `name` 이 블록의 글이라 찾기에 나온다. 마크다운으로는 `[오사카성](geo:34.6873,135.5262)` 이나 `[수족관](https://maps.apple.com/place?place-id=I521E602783BA9605)` 이다. hub 가 마크다운을 읽을 때는 둘 다 링크로 남는다 |
| `paragraph`, `heading` 의 `dir` | `ltr`, `rtl`. 없으면 글을 보고 화면이 정한다 |

hub 가 쓰는 글은 지도나 방향이 들어 있을 때만 문서를 3으로, `placeId` 가 있는 지도가 있을 때만 4로 올린다. 그래서 버전 2의 편집기도 그런 것이 없는 메모는 계속 고친다.

#### 프로그램이 본문을 고치기

토큰을 쓰는 프로그램은 Yjs 를 모른다. 마크다운을 보내면 hub 가 지금의 본문과 견줘 **다른 곳만** 고친다. 그래서 같은 때 다른 기기에서 쓴 글이 남고, 블록의 id 와 마크다운에 없는 색과 글꼴도 남는다. 읽은 마크다운을 그대로 보내면 아무것도 바뀌지 않는다.

```json
{ "id": "7c2e...", "markdown": "- [ ] 버터", "position": { "after": "b1f0..." } }
```

- 모든 요청에 `id`(UUID)를 넣을 수 있다. 같은 `id` 를 다시 보내면 한 번만 하고 같은 답을 준다. 답은 `revision`, `seq`, 새 블록의 `blockIds` 다.
- `position` 은 `"start"`, `"end"`(기본값), `{ "after": 블록 id }`, `{ "heading": 제목의 글 }` 이다. `heading` 은 그 제목에 딸린 것의 끝이다. 목록의 항목 뒤에 같은 종류의 목록을 넣으면 항목이 되고, 다른 것은 목록의 뒤로 간다.
- `PATCH blocks/{blockId}` 는 `text`(그 블록의 글만, 아래 블록은 그대로), `markdown`(블록을 통째로), `isChecked` 를 받는다. `text` 와 `markdown` 은 함께 쓰지 못한다.
- `PUT markdown` 에 읽었을 때의 `revision` 을 넣으면 그 사이에 누가 고쳤을 때 409 `MEMO_CONFLICT` 다.
- `PATCH markdown` 은 `append` 나 `replace: { find, with, all }` 하나를 받는다. `find` 는 마크다운에 꼭 하나 있어야 한다. 여러 곳을 모두 바꾸려면 `all` 을 켠다.
- `POST blocks/move` 는 `blockIds`(100개까지), `pageId`(없으면 같은 페이지), `position` 을 받는다. 옮긴 블록의 id 는 그대로다. 받는 쪽에 쓸 수 없으면 아무것도 옮기지 않는다.
- `POST duplicate` 는 200페이지까지 함께 복제한다. 본문은 `{ "id": 새 페이지의 id }` 나 `{}` 다. 복제한 페이지끼리의 링크는 복제본을 가리킨다.

마크다운에 표시가 없는 블록은 다음처럼 적는다. 태그는 한 줄에 하나씩, 앞뒤에 빈 줄을 두고 쓴다.

| 블록 | 마크다운 |
| --- | --- |
| 콜아웃 | 이모지 하나와 빈칸으로 시작하는 인용 |
| 토글 | `<details>`, `<summary>제목</summary>` |
| 단 | `<columns>` 안에 `<column width="0.5">` 2~5개 |
| 탭 | `<tabs>` 안에 `<tab title="제목">` |
| 동기화 블록 | `<synced>` |
| 밑줄, 형광펜 | `<u>`, `<mark>` |
| 수식 | `$x$`, `$$` 로 감싼 블록 |
| 다른 메모 | `[제목](/app/p/<페이지 id>)`. 글이 그 메모의 제목과 같으면 제목을 따라 바뀌는 멘션이 된다 |
| 그림 | 문단에 그림만 있으면 그림 블록이 된다. 첨부는 `![설명](/app/f/<첨부 id>)`, 다른 사이트의 그림은 그 주소 |
| 북마크 | `bookmark` 라는 제목의 링크로 시작하는 인용. `> [제목](https://example.com/a "bookmark")` 다음에 빈 인용 줄, 그다음에 설명 한 줄. 설명은 없어도 된다. 다른 문단이 더 있으면 인용 안의 북마크가 된다. 블로그도 같은 모양을 카드로 그린다 |
| 영상, 소리, 파일, 넣은 화면 | 링크로 적힌다. 읽기만 되고, 바꾸지 않은 것은 그대로 남는다 |
| 태그 | `#여행`, `#일/회의`. 숫자만 있으면 태그가 아니다 |

목차와 이동 경로는 마크다운에 나오지 않는다. 본문을 통째로 바꿔도 지워지지 않는다.

화면은 `document` 를, 토큰을 쓰는 프로그램은 `blocks` 와 `markdown` 을 쓴다. 본문의 조각은 편집기의 내부 형식이라 토큰에는 열지 않는다. `link-preview` 는 남이 준 주소를 여는 일이므로 `public_host` 의 검사를 거치고, 512KB 와 5초까지만 읽는다. 읽지 못한 주소는 오류가 아니라 `url` 만 있는 답을 준다.

### 첨부

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `POST /files/prepare` | 올릴 자리를 잡는다. 이미 있는 내용이면 올리지 않는다 | write | H4 |
| `GET /files?kind=&pageId=&cursor=` | 첨부 모아 보기. 본문에 있는 것만, 새것부터. 휴지통의 페이지에만 있는 것은 뺀다 | read | H4 |
| `GET /files/{id}` | 정보, 뽑아낸 글자와 받아쓴 글, 5분짜리 주소 | read | H4 |
| `PATCH /files/{id}` | 이름, 뽑아낸 글자, 받아쓴 글, 폭과 높이 | write | H4 |
| `DELETE /files/{id}` | 모든 본문에서 지우기. 되살릴 수 없다 | delete | H4 |

```json
{ "id": "5e0c...", "name": "숙소.png", "mimeType": "image/png", "sizeBytes": 48213, "fileHash": "9f86...", "width": 1200, "height": 800 }
```

- `fileHash` 는 내용의 SHA-256(소문자 16진수 64자)이고 꼭 있어야 한다. `kind` 는 `mimeType` 에서 정한다. 스캔과 그리기만 `scan`, `drawing` 이라고 적는다.
- 답은 `{ "file": {...}, "upload": {...} }` 다. `upload` 는 드라이브의 준비와 같은 모양(`uploadUrl`, `uploadToken`)이고, 내용은 드라이브와 같은 방법으로 보낸다. 같은 내용이 이미 있으면 `upload` 가 `null` 이고 바로 쓸 수 있다.
- 본문에는 `fileId` 만 적는다. 올리기가 끝나기 전에 넣어도 된다. 다른 기기는 `status` 가 `ready` 가 될 때까지 기다리는 모습을 보인다. 내용이 없어진 파일은 `status` 가 `null` 이다.
- 자르거나 표시한 그림, 다시 그린 그림은 새 파일로 올리고 본문의 `fileId` 를 바꾼다. 옛 파일은 되돌리기와 편집 이력이 쓰므로 적어도 30일 동안 남는다.
- 첨부는 드라이브의 용량을 함께 쓴다. 드라이브의 목록에는 나오지 않는다. 드라이브에 있는 것과 같은 내용이어도 따로 저장한다. 드라이브에서 지워도 메모에 남아야 하기 때문이다.

### 태그와 검색

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /tags` | 태그의 이름, 색, 쓰는 메모의 수. 휴지통의 메모만 쓰는 태그는 나오지 않는다 | read | H5 |
| `PATCH /tags/{id}` | 이름, 색. 있는 이름으로 바꾸면 합친다. 본문과 스마트 폴더까지 고친다 | write | H5 |
| `POST /tags/delete` | `ids` 를 본문에서 모두 지우기. 그 태그만 찾는 스마트 폴더는 휴지통으로 간다. `isTrial` 을 켜면 지우지 않고 그 스마트 폴더와 메모의 수만 알려 준다 | delete | H5 |
| `GET /search?q=&cursor=` | 낱말로 찾기. 조건을 더하려면 `POST /pages/query` 를 쓴다 | read | H5 |

태그는 본문의 `#태그` 에서 온다. 메모마다 `tags` 에 이름이 있다. 이름을 바꾸면 쓰는 메모의 본문과 스마트 폴더의 조건을 모두 고치고, 있는 태그의 이름으로 바꾸면 하나로 합친다. 대소문자만 다른 것은 같은 태그다.

### 모양과 설정

```json
{ "cover": { "type": "file", "fileId": "5e0c...", "offset": 0.3 }, "style": { "font": "serif", "isWide": true, "paper": "lines" } }
```

- `cover` 는 `color`(색의 이름), `file`(첨부), `url`(https 의 그림)이다. `offset` 은 높은 그림의 어디를 보일지다. 0이 맨 위, 1이 맨 아래다.
- `style` 은 `font`(`default`, `serif`, `mono`), `isSmall`, `isWide`, `paper`(`none`, `lines`, `wideLines`, `grid`, `wideGrid`), `color`, `sort`, `groupsByDate`, `isGallery` 다. 통째로 바꾼다. 없는 것은 설정을 따른다.
- `GET /settings` 는 `timeZone`(기본값 `Asia/Seoul`), `weekStartsOn`, `defaultSort`(`editedAt`, `createdAt`, `title`), `groupsByDate`, `firstLine`(`title`, `heading`, `subheading`, `body`), `sortsCheckedItems`, `detectsTags`, `mathResults`(`insert`, `suggest`, `off`), `continuesQuickNote`, `hidesTitles`(푸시에서 제목 빼기), `showsCalendar`(고르지 않았으면 `null`), `client` 를 준다. `client` 는 화면이 이름을 정해 쓰는 자리이고 16KB 까지다. `PATCH` 는 보낸 것만 바꾸고, `client` 안에서 `null` 인 이름은 지운다.
- `chosen` 은 사람이 고른 설정의 이름이다. `["groupsByDate"]` 처럼 온다. 여기에 없으면 아직 고르지 않은 것이라 화면이 기본값을 정해도 된다. 꺼 둔 것도 고른 것이면 들어 있다.
- 태그나 설정이 바뀌면 `changes` 의 답에 `tags` 나 `settings` 가 통째로 있다.

### 편집 이력

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /pages/{id}/history` | 버전과 활동을 시간순으로 함께. 누가, 언제, 무엇으로, 무엇을 | read | H6 |
| `GET /pages/{id}/versions` | 버전만. 누가, 언제, 이름 | read | H6 |
| `POST /pages/{id}/versions` | 지금을 남기기. `name` 을 주면 지워지지 않는다. 화면은 글을 멈추면 이름 없이 부른다 | write | H6 |
| `GET /pages/{id}/versions/{versionId}` | 그때의 본문. 비교는 화면이 한다 | 없음 | H6 |
| `GET /pages/{id}/versions/{versionId}/markdown` | 그때의 본문을 마크다운으로 | read | H6 |
| `PATCH`, `DELETE /pages/{id}/versions/{versionId}` | 이름 바꾸기, 지우기 | 없음 | H6 |
| `POST /pages/{id}/versions/{versionId}/restore` | 되돌리기. 새 수정으로 얹는다. `blockId` 를 주면 그 블록만 | write | H6 |

- 목록 셋은 `cursor` 와 `limit`(기본 50, 최대 100)을 받고 새것부터 준다. `cursor` 는 앞의 답의 `nextCursor` 다.
- `history` 의 항목은 `type` 으로 가른다. `activity` 는 `kind`, `source`(`app`, `token`), `tokenName`, `userName`, `details`, `startedAt`, `endedAt` 이다. `version` 은 `id`, `reason`(`auto`, `manual`, `restore`), `name`, `title`, `revision`, `userName`, `createdAt` 이다.
- 같은 사람이 같은 프로그램으로 같은 일을 10분 안에 다시 하면 한 줄로 본다. 이름을 두 번 바꾸면 `details.from` 은 처음 이름이다.
- `kind` 는 `created`, `edited`, `renamed`, `moved`, `trashed`, `restored`, `archived`, `unarchived`, `version_restored`, `published`, `unpublished` 다. 더 늘어난다. 모르는 종류는 화면이 건너뛴다.
- 버전 하나의 답에는 `schemaVersion` 과 `update`(그때의 문서 전체, base64)가 있다.
- `POST versions` 는 글과 제목이 마지막 버전과 같으면 새로 만들지 않고 그 버전에 이름을 붙인다. 이름이 있는 버전은 지워지지 않고, 한 메모에 200개까지다(422). `PATCH` 로 `name` 을 `null` 로 바꾸면 다시 때가 되어 지워진다. 이름 없이 남긴 것의 `reason` 은 `auto` 다.
- 되돌리기는 바로 앞의 메모를 `restore` 버전으로 남긴 뒤에 한다. 그래서 되돌린 것도 되돌릴 수 있다. 통째로 되돌리면 제목도 그때의 것이 된다. `id` 를 주면 같은 요청을 다시 보내도 한 번만 된다.
- `blockId` 의 블록이 지금 있으면 그 자리에서 바뀌고, 지워졌으면 맨 끝에 돌아온다.
- 토큰이 `PUT /pages/{id}/markdown` 으로 본문을 통째로 바꾸기 앞에도 버전을 남긴다.

### 데이터베이스

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /databases/{id}` | 데이터베이스와 소스, 속성, 선택지, 보기를 한 번에. 답은 `{ "page", "sources", "views" }` | read | H7 |
| `POST /databases/{id}/sources`, `PATCH`, `DELETE /sources/{id}` | 소스. 지우면 행도 휴지통으로 간다. 마지막 하나는 지울 수 없다 | write, delete | H7 |
| `POST /sources/{id}/move`, `/restore` | 소스를 행과 함께 다른 데이터베이스로(`databaseId`), 지운 소스 되살리기 | write | H7 |
| `POST /sources/{id}/properties`, `PATCH`, `DELETE /properties/{id}` | 속성. `PATCH` 는 값을 바꾸지 않는 것만 고친다 | write, delete | H7 |
| `POST /properties/{id}/type` | 종류를 `type` 으로 바꾸면 잃는 값의 수. 아무것도 바꾸지 않는다. 답은 `{ "valueCount", "lostCount" }` | read | H7 |
| `PUT /properties/{id}/type` | 종류를 바꾼다. 읽을 수 있는 값은 새 종류로 옮긴다 | write | H7 |
| `POST /properties/{id}/restore`, `/duplicate` | 지운 속성 되살리기(90일 동안), 값까지 복제 | write | H7 |
| `POST /properties/{id}/options`, `PATCH`, `DELETE /options/{id}` | 선택지. 다른 선택지의 이름으로 바꾸면 둘을 합친다 | write, delete | H7 |
| `PATCH /pages/{id}/values` | 한 행의 값 여러 개. `{ "values": { "<속성 id>": 값 } }` | write | H7 |
| `PATCH /sources/{id}/values` | 여러 행의 값. `{ "rows": [{ "pageId", "values" }] }`. 행 500개까지이고, 하나라도 거절되면 모두 그대로다 | write | H7 |
| `GET /pages/{id}/values/{propertyId}` | 관계가 가리키는 행 모두. 100개씩, `{ "count", "items": [{ "id", "title", "icon" }], "nextCursor" }`. 휴지통의 행은 뺀다 | read | H9 |
| `PATCH /pages/{id}/values/{propertyId}` | 관계에 더하고 빼기. `{ "add": [], "remove": [] }`. 나머지는 그대로다 | write | H9 |
| `POST /sources/{id}/query` | 조건, 정렬, 묶기, 계산. 아래의 "데이터베이스의 조회" | read | H8 |
| `POST /views`, `PATCH`, `DELETE /views/{id}`, `POST /views/{id}/duplicate` | 보기. 데이터베이스의 마지막 하나는 지울 수 없다 | write, delete | H8 |
| `PUT /views/{id}/preference`, `DELETE` | 나만의 조건과 정렬 | write | H8 |
| `POST /formulas/check` | 수식의 오류, 결과의 종류, 한 행의 값. 저장하지 않는다 | read | H9 |
| `GET /sources/{id}/templates` | 템플릿의 목록. 템플릿은 `isTemplate` 인 페이지다. 아래의 "템플릿" | read | H10 |
| `GET /my-tasks` | 할 일로 정한 소스에서 아직 끝나지 않은 내 일. 기한이 빠른 것부터, `cursor` 와 `limit` | read | H10 |
| `GET /sources/{id}/csv` | CSV 로 내보내기. `viewId` 를 주면 그 보기의 조건, 순서, 열대로 | read | H10 |
| `POST /sources/{id}/csv` | CSV 를 행으로 더하기. `{ "id", "csv" }`. 한 번에 500줄, 1MB 까지 | write | H10 |

소스와 속성, 선택지를 바꾸는 주소의 답은 모두 바뀐 소스 하나다. 속성과 선택지가 순서대로 들어 있어서 화면은 통째로 바꾸면 된다.

```json
{
  "id": "0b6e...",
  "databaseId": "3f1c...",
  "title": "할 일",
  "icon": null,
  "description": null,
  "position": "a0",
  "settings": { "layout": { "77aa...": "hidden_when_empty" } },
  "trashedAt": null,
  "properties": [
    { "id": "51d0...", "name": "이름", "type": "title", "config": {}, "description": null, "position": "a0", "deletedAt": null, "options": [] },
    {
      "id": "77aa...", "name": "상태", "type": "status", "config": { "default": { "status": "c1..." } }, "description": null, "position": "a1", "deletedAt": null,
      "options": [{ "id": "c1...", "name": "시작 전", "color": "gray", "description": null, "group": "todo", "position": "a0" }]
    }
  ]
}
```

- 데이터베이스는 `POST /pages` 에 `kind: "database"` 로 만든다. 소스 하나와 제목 속성 `이름` 이 함께 생긴다. 폴더는 `POST /pages/{id}/convert` 에 `{ "kind": "database" }` 를 보내 바꾼다. 안의 메모가 행이 되고, 되돌릴 수 없다. 안에 폴더가 있으면 409.
- 행은 `POST /pages` 에 `sourceId` 와 `values` 를 주어 만든다. `parentId` 로 데이터베이스만 주면 첫 소스에 들어간다. 보내지 않은 속성에는 기본값(`config.default`)이 들어가고, `null` 을 보내면 비운다.
- 행의 페이지에는 `sourceId` 와 일련번호 `itemNumber` 가 있고, `GET /pages/{id}` 에는 `values` 가 있다. 빈 속성은 `values` 에 없다.
- 행을 다른 소스로 옮기면 이름과 종류가 같은 속성의 값이 따라간다. 선택지는 이름으로 찾고 없으면 만든다. 나머지 값은 남아 있다가 돌아오면 다시 보인다. 일련번호는 옮길 때마다 새로 받는다.
- 폴더와 데이터베이스는 행이 될 수 없다(409 `MEMO_ROWS_ARE_PAGES`).
- 행은 목록 `all`, `bootstrap` 의 최근에 고친 메모와 개수에 넣지 않는다. 검색, 태그, 스마트 폴더, `parentId` 로 여는 목록에는 나온다.
- 구조(소스, 속성, 선택지)는 연결된 상태에서만 바꾼다. 여러 기기가 떨어진 채 고친 구조를 합치면 값의 뜻이 달라지기 때문이다. 값은 오프라인에서도 `value.set` 으로 바꾼다.
- 데이터베이스를 읽기 전용으로 두면 구조만 잠긴다. 행의 값과 본문은 고칠 수 있다.

값은 종류를 이름으로 가진 물체 하나다. 종류가 속성과 다르면 400 `MEMO_VALUE_INVALID` 다.

| 종류 | 값 |
| --- | --- |
| `text`, `url`, `email`, `phone` | `{ "text": "우유" }`. 글자다. 꾸밈은 저장하지 않는다 |
| `number` | `{ "number": 12.5 }` |
| `checkbox` | `{ "checkbox": true }`. 끈 것은 빈 값이다 |
| `select`, `status` | `{ "select": "<선택지 id>" }` |
| `multi_select` | `{ "multi_select": ["<선택지 id>", ...] }`. 100개까지, 보낸 순서대로 |
| `date` | `{ "date": { "from": "2027-02-03", "to": null, "timeZone": null } }`. 시각이면 `2027-02-03T04:00:00.000Z` 와 `Asia/Seoul`. `from` 과 `to` 는 둘 다 날짜거나 둘 다 시각이다 |
| `person` | `{ "person": ["<사용자 id>"] }`. 공유(H15) 전에는 나만 넣을 수 있다 |
| `files` | `{ "files": ["<첨부 id>"] }`. 먼저 `/files/prepare` 로 올린다 |
| `place` | `{ "place": { "name": "빵집", "address": "서울 마포구", "latitude": 37.56, "longitude": 126.92 } }`. `address` 는 없어도 된다. Apple 지도에서 찾아 고른 곳은 `{ "place": { "name": "수족관", "placeId": "I521E602783BA9605" } }` 다. 이때 `name` 은 사용자가 찾을 때 쓴 말이고 주소와 좌표는 없어야 한다. Apple 의 계약이 장소 번호만 저장하게 하므로 나머지는 화면이 볼 때마다 묻는다. 둘을 섞거나 둘 다 없으면 400 이다. 이름으로 찾고 정렬한다 |
| `verification` | `{ "verification": { "until": "2027-06-01" } }`. 기한이 없으면 `null` 이다. 누가(`by`) 언제(`at`) 확인했는지는 hub 가 적는다. 지난 기한은 화면이 견준다 |
| `relation` | `{ "relation": ["<행의 페이지 id>"] }`. 1,000개까지. 행에는 처음 100개만 온다 |
| `rollup`, `formula` | 읽기만 된다. `{ "formula": { "number": 3 } }` 처럼 안에 결과가 있다. 결과는 `text`, `number`, `checkbox`, `date`, `person`, `page`, `list` 다 |

`title`, `unique_id`, `created_time`, `created_by`, `edited_time`, `edited_by` 는 페이지에서 읽는다. 값으로 쓰면 400 이다.

관계는 다른 소스의 행을 가리킨다.

- `POST /sources/{id}/properties` 에 `{ "name": "프로젝트", "type": "relation", "config": { "relation": { "sourceId": "..." } }, "mirror": { "name": "할 일" } }` 를 보낸다. `mirror` 를 주면 저쪽 소스에도 이 관계를 거꾸로 보이는 속성이 생긴다. 같은 소스를 가리켜도 된다.
- 거꾸로 보이는 속성은 `mirrorOf` 에 원래 관계의 id 가 있다. 값은 원래 관계에만 저장하고, 어느 쪽에서 고쳐도 같은 것이 바뀐다. 바뀐 저쪽 행도 `/changes` 에 온다.
- `config.isSingle` 이면 한 행만 가리킨다. 거꾸로 보이는 쪽에서 더하면 그 행은 앞의 것에서 빠진다.
- 나중에 `PATCH /properties/{id}` 의 `mirror` 로 저쪽을 만들고, `null` 로 없앤다. 가리키는 소스는 바꿀 수 없다. 관계를 지우면 저쪽도 함께 지워지고 함께 되살아난다.
- 값을 통째로 보내면 바꾸기다. 여러 기기가 함께 쓰거나 100개가 넘으면 `PATCH /pages/{id}/values/{propertyId}` 나 `/mutations` 의 `relation.change` 로 더하고 뺀다.
- 휴지통에 간 행도 `values` 에는 남는다. 화면은 가진 페이지의 `trashedAt` 을 보고 숨긴다. 되살리면 다시 보인다.

롤업은 관계가 가리키는 행의 값을 모은다. `{ "rollup": { "relationId", "propertyId", "function" } }`. `function` 은 `show_original`, `show_unique` 와 조회의 계산 가운데 상태마다 세는 둘을 뺀 나머지다.

수식은 `{ "formula": { "expression": "prop(\"값\") * 1.1" } }` 다. 이름과 뜻은 Notion 의 수식과 같다.

- 속성은 `prop("이름")`, 다른 행의 속성은 `page.prop("이름")` 으로 읽는다. 저장할 때 이름을 속성의 id 로 바꾸므로 이름을 고쳐도 깨지지 않는다. 화면은 id 를 이름으로 보인다.
- 점 표기(`prop("책").map(current.prop("값")).sum()`), `if`, `ifs`, `let`, `lets`, `? :`, `and`, `or`, `not`, `/* 설명 */` 이 된다.
- 글: `length`, `substring`, `contains`, `test`, `match`, `replace`, `replaceAll`, `lower`, `upper`, `trim`, `repeat`, `padStart`, `padEnd`, `format`, `formatNumber`, `link`, `style`, `unstyle`, `split`, `join`. 꾸밈과 링크는 글자만 남긴다.
- 숫자: `add` 부터 `pow` 까지의 셈, `min`, `max`, `sum`, `median`, `mean`, `abs`, `round`, `ceil`, `floor`, `sqrt`, `cbrt`, `exp`, `ln`, `log10`, `log2`, `sign`, `pi`, `e`, `toNumber`.
- 날짜: `now`, `today`, `minute`, `hour`, `day`(월요일이 1), `date`, `week`, `month`, `year`, `dateAdd`, `dateSubtract`, `dateBetween`, `dateRange`, `dateStart`, `dateEnd`, `timestamp`, `fromTimestamp`, `formatDate`, `parseDate`.
- 목록: `at`, `first`, `last`, `slice`, `concat`, `sort`, `reverse`, `unique`, `includes`, `find`, `findIndex`, `filter`, `some`, `every`, `map`, `flat`, `count`. 안에서 `current` 와 `index` 를 쓴다. 사람과 페이지: `name`, `email`, `id`.
- 틀린 수식과 스스로를 읽는 수식은 400 `MEMO_FORMULA_INVALID` 다. 어디가 틀렸는지는 `POST /formulas/check` 에 `{ "sourceId", "expression", "pageId" }` 를 보내 안다. 답은 `{ "error": { "message", "position" }, "result": { "type": "number" }, "expression", "value" }` 다. `position` 은 JavaScript 가 글자를 세는 단위다.
- 다른 롤업과 수식을 15단까지 읽는다. 한 행의 계산이 너무 길거나 답이 없으면 값이 비어 있다.

롤업과 수식의 값은 저장하지 않는다. `GET /pages/{id}`, 값을 바꾼 답, `POST /sources/{id}/query` 에만 있고 `/changes` 에는 없다. 다른 행이나 시각이 바뀌면 저절로 달라지기 때문이다. 화면은 보이는 행을 조회해서 채운다.

템플릿은 페이지를 만들 때 베끼는 페이지다. 데이터베이스의 템플릿은 행을, 밖의 템플릿은 보통 메모를 만든다.

- `POST /pages` 에 `sourceId` 와 `isTemplate: true` 를 주면 템플릿이다. 값, 본문, 하위 페이지, 안에 있는 데이터베이스까지 보통 페이지처럼 고친다. 행의 조회, 검색, 번호 매기기에는 들어가지 않는다.
- `POST /pages` 에 `templateId` 를 주면 템플릿과 그 아래의 모든 것을 베껴 행을 만든다. 요청에 있는 `title`, `icon`, `cover`, `values` 가 템플릿의 것보다 앞선다. `markdown` 은 함께 쓸 수 없다(409 `MEMO_NO_TEMPLATE`). 같은 `id` 로 다시 보내면 만든 것을 그대로 돌려준다.
- 만들 때 정해지는 값은 소스의 `settings.templates` 에 `{ "<템플릿 id>": { "<속성 id>": "today" } }` 로 둔다. `today`, `now`, `me`(만드는 사람)가 있다. 본문에서는 `from` 이 `today` 나 `now` 인 `dateMention` 이 그날로 바뀐다.
- `sourceId` 없이 `isTemplate: true` 면 데이터베이스 밖의 템플릿이다. 폴더에 두어도 되고, 목록은 `GET /pages?view=templates` 다. `view=all` 과 `recent`, 검색, 메모의 수, 배포한 페이지에는 나오지 않는다. `parentId` 로 여는 목록과 `/changes` 에는 `isTemplate` 과 함께 나온다.
- 데이터베이스 밖의 템플릿으로 만들 때는 `parentId` 와 `position` 이 새 메모의 자리다. 없으면 기본 폴더다. 데이터베이스를 주면 첫 소스의 행이 된다. 남의 공간의 템플릿으로 내 공간에 만들 수는 없다(409 `MEMO_OTHER_SPACE`).
- `PATCH /pages/{id}` 의 `isTemplate` 으로 있는 메모를 템플릿으로 바꾸고 되돌린다. 행, 폴더, 잠그거나 공유하거나 배포한 메모는 409 `MEMO_NO_TEMPLATE` 다.
- 템플릿 안에 끼운 보기의 조건이 템플릿을 가리키면, 만든 행에서는 그 행을 가리킨다.
- 화면이 처음 고르는 템플릿은 `settings.defaultTemplateId` 다. hub 는 저절로 쓰지 않는다.

소스의 `settings` 는 `PATCH /sources/{id}` 로 통째로 바꾼다. 맞지 않는 속성을 가리키면 400 `MEMO_PROPERTY_CONFIG` 다.

| 칸 | 뜻 |
| --- | --- |
| `layout` | 행을 페이지로 열 때 속성을 보이는 방법 |
| `defaultTemplateId`, `templates` | 위의 템플릿 |
| `parentId` | 하위 항목. 같은 소스를 가리키는 `isSingle` 관계의 id 다. 스스로의 아래로 넣으면 400 `MEMO_TREE_CYCLE` 다 |
| `dependencies` | 의존 관계. `{ "relationId", "dateId", "shift", "skipsWeekends" }`. `relationId` 는 먼저 끝나야 하는 행을 가리키는, 같은 소스의 관계다 |
| `page` | 행을 페이지로 열 때의 배치. `{ "pinned", "place" }`. `pinned` 는 제목 아래에 크게 보일 속성의 id 4개까지, `place` 는 나머지 속성의 자리로 `top`(기본, 본문 위)이나 `side`(본문 옆)다 |
| `sprints` | 스프린트. `{ "relationId", "dateId", "statusId" }`. `relationId` 는 이 소스의 행에서 스프린트로 가는 `isSingle` 관계, `dateId` 와 `statusId` 는 그 스프린트 소스의 날짜와 상태다. 시작과 끝은 화면이 `/mutations` 로 한다 |
| `tasks` | 할 일. `{ "statusId", "dateId", "personId" }`. `statusId` 는 상태나 체크박스다. `personId` 가 있으면 내가 들어 있는 행만 내 일이다 |

`dependencies.shift` 는 행의 날짜가 바뀌었을 때 기다리는 행을 어떻게 할지다. `never` 는 그대로 두고, `keep_gaps` 는 같은 만큼 옮기고, `when_overlapping` 은 겹칠 때만 겹치지 않을 만큼 뒤로 옮긴다. 기다리는 행을 기다리는 행도 이어서 옮기고, 옮긴 행은 모두 `/changes` 에 온다. `skipsWeekends` 면 토요일과 일요일에 시작하지 않는다. 한 번에 500행까지다.

CSV 는 첫 줄이 속성의 이름이다. 쉼표, 쌍반점, 탭으로 나눈 것을 모두 읽는다.

- 이름이 같은 속성에 넣고, 없는 이름이면 속성을 만든다. 새 속성의 종류는 내용을 보고 숫자, 날짜, 체크박스, 주소, 선택, 글 가운데서 고른다. 제목 속성의 이름과 같은 열이 제목이 되고, 없으면 첫 열이 제목이다.
- 속성의 종류에 맞지 않는 칸은 비우고 그 수를 `lostCount` 로 알린다. 사람, 파일, 관계, 롤업, 수식의 열은 넣지 않는다.
- 같은 `id` 로 다시 보내면 행이 또 생기지 않는다. 500줄이 넘으면 화면이 첫 줄을 붙여 나눠 보내고, 조각마다 다른 `id` 를 쓴다.
- 내보낸 파일은 UTF-8 이고 앞에 BOM 이 있어서 엑셀에서도 한글이 깨지지 않는다. 롤업과 수식은 결과를 적는다.

표나 목록의 블록은 데이터베이스로 바꿀 수 있다. 답은 `{ "page", "revision", "seq", "blockIds" }` 이고 `page` 가 새 데이터베이스다.

- 표는 첫 줄이 제목 줄이면 속성의 이름이 되고, 첫 열은 행의 제목, 나머지 열은 글자 속성이 된다. 숫자나 날짜로 바꾸는 것은 속성의 종류 바꾸기로 한다.
- 목록은 `blockId` 의 항목이 있는 목록 전체를 바꾼다. 항목마다 한 행이고, 할 일이면 `완료` 속성이 생긴다. 항목 안의 내용은 행의 본문으로 간다. 표의 칸에 있던 그림도 같다.
- 바꾼 자리에는 데이터베이스를 보이는 블록이 남는다. 본문의 편집 이력으로 되돌리면 표가 돌아오고 데이터베이스는 그대로 남는다.
- 한 번에 200줄까지다(422 `MEMO_LIMIT_REACHED`).

보기는 소스를 보이는 방법이다.

```json
{
  "id": "1b7c...",
  "pageId": "3f1c...",
  "sourceId": "0b6e...",
  "blockId": null,
  "name": "이번 주",
  "type": "board",
  "config": {
    "filter": { "match": "all", "conditions": [{ "propertyId": "aa01...", "operator": "within", "value": { "this": "week" } }] },
    "sorts": [{ "propertyId": "aa01...", "direction": "asc" }],
    "group": { "propertyId": "77aa...", "by": "status_group" },
    "calculations": [{ "propertyId": "bb02...", "function": "sum" }],
    "properties": [{ "propertyId": "bb02...", "isVisible": true, "width": 120 }],
    "card": { "picture": "cover", "size": "medium", "isFitted": false, "hasColoredColumns": true }
  },
  "position": "a1",
  "revision": 3,
  "preference": { "sorts": [{ "field": "title", "direction": "asc" }] }
}
```

- `type` 은 `table`, `board`, `list`, `gallery`, `calendar`, `timeline`, `feed`, `chart`, `map`, `form`, `dashboard` 다. 뒤의 다섯 가지는 아래의 "차트, 지도, 대시보드" 와 "양식" 에 있다.
- 소스를 만들면 그 소스의 표 보기가 함께 생긴다. 소스를 지우거나 옮겨서 보일 것이 없어지면 남은 소스의 표 보기를 만든다.
- `config` 는 통째로 바꾼다. 나머지 칸: `subgroup`, `colors`(조건에 맞는 행의 색, 20개까지), `pageSize`(10~100), `opensIn`(`side`, `center`, `full`), `frozenColumns`, `datePropertyId`, `endPropertyId`, `scale`(`hours`, `day`, `week`, `two_weeks`, `month`, `quarter`, `year`), `hasTable`.
- 속성을 지우거나 종류를 바꾸면 그 속성의 조건을 보기에서 뺀다. 정렬, 묶기, 계산에 남은 것은 없는 것으로 본다.
- `preference` 는 요청한 사람의 것이다. 조건과 정렬만 있고, 있으면 보기의 것 대신 쓴다. 읽기 전용인 데이터베이스에서도 고칠 수 있다.
- 본문에 끼운 보기는 데이터베이스를 가리키는 `childPage` 나 `pageLink` 블록에 붙인다. 보기의 `pageId` 는 그 본문의 페이지, `blockId` 는 그 블록이다. 소스는 다른 데이터베이스의 것이어도 된다. 보기가 없는 블록은 그냥 링크로 보인다. 새 블록을 만들지 않아서 옛 화면과 마크다운에서도 링크로 읽힌다. 한 페이지에 100개까지고, 페이지를 복제하면 보기도 복제한다.

#### 차트, 지도, 대시보드

숫자는 hub 가 세고 그림은 화면이 그린다. 보기의 `config` 에 그리는 방법을 둔다.

```json
{
  "type": "chart",
  "config": {
    "group": { "propertyId": "77aa..." },
    "subgroup": { "propertyId": "aa01...", "by": "month" },
    "chart": {
      "type": "column",
      "value": { "propertyId": "bb02...", "function": "sum" },
      "stack": "normal", "sort": "group", "height": "medium",
      "isCumulative": false, "isSmooth": false, "isFilled": false, "hidesZero": false,
      "hasLegend": true, "hasLabels": false, "hasGrid": true,
      "color": "blue", "groupLabel": "상태", "valueLabel": "금액", "min": 0, "max": null,
      "lines": [{ "value": 50000, "label": "목표", "color": "red" }], "caption": ""
    }
  }
}
```

- **차트.** `type` 은 `column`, `bar`, `line`, `donut`, `number` 다. `group` 이 막대나 점이나 조각이고 `subgroup` 이 그 안의 색이다. `value` 가 없으면 행의 수다. `stack` 은 `normal`, `percent`, `side_by_side`, `sort` 는 `group`, `ascending`, `descending`, `height` 는 `small`, `medium`, `large`, 기준선은 10개까지다.
- **차트의 숫자.** `POST /sources/{id}/query` 에 `{ "viewId", "limit": 0 }` 을 보낸다. `limit` 이 0 이면 행 없이 `count` 와 `calculations`, `groups` 만 온다. `calculations` 를 보내지 않으면 `value` 의 계산이 들어 있다. 조각을 눌러 행을 볼 때는 `groupKeys` 를 준다.
- **지도.** `config.map` 은 `{ "propertyId": "<place 속성>", "height": "medium" }` 이다. 지도 그림은 화면이 Apple 지도에서 받는다. hub 는 좌표를 주고, 관리자에게는 `GET /maps/token` 으로 지도의 토큰도 준다.
- **피드.** 행의 본문을 이어 보인다. 행은 조회로, 본문은 `GET /pages/{id}/markdown` 이나 본문 주소로 보이는 만큼만 받는다.
- **대시보드.** 보기 여럿을 한 화면에 둔다. `sourceId` 없이 만들고, 그 위의 보기는 `blockId` 에 대시보드의 `id` 를 주어 만든다. `config.dashboard` 는 `{ "rows": [{ "height": "small", "widgets": [{ "viewId", "width" }] }], "filters": [{ "sourceId", "filter" }] }` 다. 폭은 12칸이고 한 줄에 4개, 모두 12개까지다. 대시보드 안의 대시보드는 안 된다.
- **함께 쓰는 조건.** `filters` 는 화면이 그 소스를 조회할 때 `also` 로 보낸다. `also` 는 보기의 조건과 내 조건에 더해지고 덮어쓰지 않는다. 배포한 대시보드에서는 조건을 내보내지 않고 hub 가 붙인다.
- 대시보드를 지우면 그 위의 보기도 지우고, 복제하면 함께 복제한다. 다른 종류의 보기를 대시보드로 바꾸거나 대시보드를 다른 종류로 바꿀 수는 없다.

#### 양식

양식은 소스의 보기다. 질문 하나가 속성 하나이고, 낸 답 하나가 행 하나다. 보기의 `config.form` 에 둔다.

```json
{
  "isOpen": true, "closesAt": null, "audience": "anyone",
  "title": "토요일 모임", "description": "", "submitLabel": "보내기",
  "doneTitle": "고맙습니다", "doneText": "", "isAnonymous": false, "respondentRole": "viewer",
  "questions": [
    { "propertyId": "51d0...", "text": "이름이 뭐예요?", "isRequired": true },
    { "propertyId": "77aa...", "isRequired": false, "isDropdown": false },
    { "propertyId": "aa01...", "isRequired": true, "maxChoices": 1, "shownIf": { "propertyId": "77aa...", "anyOf": ["true"] } }
  ]
}
```

- 새 양식은 닫혀 있다. `isOpen` 을 켜야 답을 받는다. 닫았거나 `closesAt` 이 지나면 409 `MEMO_FORM_CLOSED` 다. 주인은 닫혀 있어도 볼 수 있다.
- `audience` 는 `anyone`, `signed_in`(이 hub 의 계정), `members`(데이터베이스를 함께 보는 사람)다. `anyone` 이 아니면 로그인하지 않은 사람은 401 이다.
- 물을 수 있는 속성은 제목, 글, 숫자, 선택, 여러 선택, 상태, 날짜, 체크, 주소, 메일, 전화다. 사람, 관계, 첨부는 물을 수 없다. 모르는 사람이 남의 공간에 파일을 올리지 못하게 한다. 장소도 물을 수 없다. 양식에 장소의 질문이 있어도 `GET /forms/{id}` 에 나오지 않고, 꼭 답해야 하는 질문이어도 나머지 답을 받는다. 답에 장소 값이 있으면 400 `MEMO_VALUE_INVALID` 다.
- `text` 가 없으면 속성의 이름을 묻는다. `isLong`, `isDropdown`, `maxChoices` 는 칸의 모양이다. `shownIf` 는 앞에 있는 질문의 답이 `anyOf` 가운데 하나일 때만 묻는다. 선택지의 id 나 `true`, `false` 를 적는다.
- `GET /forms/{id}` 는 묻는 것만 준다. 묻지 않는 속성과 다른 사람의 답은 보이지 않는다. 배포한 페이지에서도 양식 보기의 행은 주지 않는다(404 `MEMO_VIEW_NOT_FOUND`).
- 답은 `POST /forms/{id}/answers` 에 `{ "id", "title", "values" }` 다. 제목 속성의 답은 `title` 이다. 같은 `id` 를 다시 보내도 행은 하나다. 묻지 않은 것은 버리고, 빠진 답은 400 의 `fields` 에 `values.<속성 id>` 로 온다.
- 주소마다 10분에 20번까지 낸다. 행은 `POST /pages` 로 만든 것과 같아서 웹훅과 실시간 소식도 똑같이 나간다.
- 로그인한 사람이 내면 `createdBy` 에 남는다. `isAnonymous` 를 켜면 남지 않는다. `respondentRole` 이 `viewer`, `commenter`, `editor` 면 낸 사람을 자기 답의 페이지에 초대하고 답의 `pageId` 로 알려 준다.

### 앱, 잠금, 알림

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `POST /api/auth/app/start`, `POST /api/auth/app/exchange` | 앱의 로그인. 시스템 브라우저에서 로그인하고 60초짜리 코드를 세션과 바꾼다. 도메인은 `auth` 다 | 없음 | H11 |
| `GET /schedules?until=` | 앞으로 울릴 것. 리마인더와 반복 템플릿. 가까운 것부터 500개까지 | read | H12 |
| `POST /schedules/{id}/complete`, `/snooze` | 알림에서 끝내기, 미루기(`{ "until" }`). 받은 알림에서도 사라진다 | write | H12 |
| `PUT /pages/{id}/recurrence`, `DELETE` | 반복 템플릿. `{ "startsAt", "timeZone", "repeat" }` | write | H12 |
| `GET /notifications` | 받은 알림. `state`(`inbox`, `unread`, `archived`), `cursor`, `limit` | read | H12 |
| `POST /notifications/read`, `/archive` | 읽음, 치우기. `{ "ids", "value" }`. `ids` 가 없으면 모두, `value` 가 `false` 면 되돌리기 | write | H12 |
| `GET /devices`, `PUT /devices/{id}`, `DELETE /devices/{id}` | 알림을 받을 기기 | 없음 | H12 |
| `POST /devices/{id}/test` | 시험 알림. `{ "isDelivered", "reason" }` | 없음 | H12 |
| `GET /vault`, `POST /vault`, `PATCH /vault` | 감싼 열쇠와 힌트, 처음 만들기, 비밀번호 바꾸기 | 없음 | H13 |
| `POST /vault/reset` | 새 비밀번호로 다시 시작. 앞의 메모는 옛 열쇠에 남는다. 다시 로그인한 지 10분 안이어야 한다 | 없음 | H13 |
| `POST /pages/{id}/lock`, `/unlock` | 암호문과 바꾸기, 읽을 수 있는 본문과 바꾸기 | 없음 | H13 |
| `POST /pages/import` | 페이지를 100개까지 한 번에 만들기. 원래의 시각을 지킨다 | write | H14 |
| `POST /pages/export` | 페이지를 100개까지 본문과 값과 함께 읽기 | read | H14 |

리마인더는 날짜에 딸려 있다. 따로 만들지 않고, 날짜를 쓰면 hub 가 예약을 만든다.

- 데이터베이스의 날짜 값에는 `reminder` 를 더한다. `{ "date": { "from": "2027-02-03", "reminder": { "before": "P1D", "alert": "alarm", "repeat": { "freq": "WEEKLY", "byDay": ["MO"] } } } }`. `null` 이나 빠진 것은 리마인더가 없다는 뜻이다.
- 본문에서는 `dateMention` 의 속성 `reminder` 가 같은 모양이다. 글자 하나(`"PT15M"`)로 적으면 `before` 만 있는 것이다. `reminderId`(UUID)를 함께 두면 블록이 바뀌어도 같은 예약으로 남는다. 본문을 저장하고 몇 초 뒤에 예약이 바뀐다.
- `before` 는 얼마나 먼저 울릴지다. ISO 8601 의 `P1D`, `PT15M` 처럼 주, 일, 시간, 분으로 적고 366일까지다. 시각이 없는 날은 사용자의 시간대로 아침 9시가 기준이다. 시간대 설정을 바꾸면 따라 옮긴다.
- `repeat` 는 캘린더의 반복과 같은 모양이다(`freq`, `interval`, `count`, `until`, `byDay`, `byMonth`, `byMonthDay`). 시계가 바뀌는 나라에서도 같은 시각에 울린다.
- 예약은 `/changes` 의 `schedules` 에도 온다. `{ "id", "pageId", "kind", "alert", "blockId", "propertyId", "startsAt", "timeZone", "repeat", "nextAt" }`. 없어지면 `deleted` 에 `schedule` 로 있다. 때가 되어 `nextAt` 이 넘어간 것은 다시 보내지 않는다. 기기는 `startsAt` 과 `repeat` 로 다음을 센다.
- 휴지통의 페이지, 템플릿, 지운 속성의 리마인더는 울리지 않는다. 되살리면 앞으로의 것부터 울린다.
- `complete` 는 반복하면 이번 것만 끝낸다. 아직 울리지 않았으면 다음 것을 건너뛴다. `snooze` 는 1년 안의 시각까지 미룬다.
- 반복 템플릿은 때가 되면 그 템플릿으로 행을 만든다. 서버가 멈춰 있었으면 켜진 뒤에 하나만 만든다.

때가 되면 hub 가 받은 알림에 `{ "id", "kind": "reminder", "pageId", "pageTitle", "scheduleId", "data": { "at", "alert", "blockId", "propertyId" } }` 를 남기고, `events` 로 `notification` 을, 닫혀 있는 기기로 푸시를 보낸다. 웹훅에는 `reminder.due` 다. 받은 알림은 180일 동안 둔다.

기기는 열릴 때마다 `PUT /devices/{id}` 로 자기를 알린다. `id` 는 기기가 만든 UUID 다.

```json
{
  "platform": "web",
  "name": "맥의 사파리",
  "subscription": { "endpoint": "https://...", "keys": { "p256dh": "...", "auth": "..." } },
  "armedSeq": 0,
  "armedUntil": null
}
```

- 브라우저는 `GET /devices` 의 `webPushKey` 로 구독하고, 받은 구독을 그대로 `subscription` 에 넣는다. 열쇠가 바뀌었으면 다시 구독한다. 구독은 어떤 답에도 나오지 않는다.
- 스스로 알람을 거는 앱은 어디까지의 변화를 보고(`armedSeq`, `/changes` 를 다 받았을 때의 번호) 언제까지 걸었는지(`armedUntil`) 알린다. 그 안의 것은 그 기기로 보내지 않는다.
- 푸시의 내용은 `{ "kind", "notificationId", "scheduleId", "pageId", "title", "data" }` 이고, 그 브라우저만 풀 수 있게 암호화된다. 설정 `hidesTitles` 를 켜면 제목과 댓글의 글을 뺀다. 24시간 안에 받지 못하면 버려지고, 같은 예약의 것은 마지막 하나만 온다.
- 기기는 20개까지다. 구독을 거둔 브라우저에는 더 보내지 않는다.

iPhone 과 Mac 의 앱은 `subscription` 대신 `apns` 를 넣는다. 둘 다 오면 `apns` 만 남긴다.

```json
{
  "platform": "ios",
  "name": "iPhone",
  "apns": { "token": "16진수", "topic": "net.gumyo.memo", "isSandbox": false },
  "armedSeq": 120,
  "armedUntil": "2027-01-31T00:00:00.000Z"
}
```

- `topic` 은 `net.gumyo.memo` 만 받는다. `isSandbox` 는 Xcode 에서 바로 넣은 앱만 참이다. `token` 은 어떤 답에도, 기록에도 나오지 않는다.
- hub 에 `APPLE_TEAM_ID`, `APPLE_KEY_ID`, `APPLE_PRIVATE_KEY` 가 없으면 받아 두기만 하고 보내지 않는다. 그때 `isReachable` 은 거짓이고 시험 알림은 503 `SERVICE_NOT_CONFIGURED` 다.
- 말은 앱이 갖고 있고 hub 는 열쇠만 보낸다. 언어를 hub 가 알 필요가 없다.

```json
{
  "aps": {
    "alert": { "title": "메모의 제목", "loc-key": "push.comment", "loc-args": ["이름", "글", "이모지"] },
    "sound": "default", "badge": 3, "thread-id": "페이지 id", "category": "reminder"
  },
  "notificationId": 1, "scheduleId": null, "pageId": "페이지 id"
}
```

| 때 | `loc-key` | `loc-args` 의 첫째와 둘째 |
| --- | --- | --- |
| 리마인더 | `push.reminder` | 없음. `category` 는 이때만 있다 |
| 언급, 댓글, 답글, 반응, 제안 | `push.mention`, `comment`, `reply`, `reaction`, `suggestion` | 사람의 이름, 댓글의 글. 셋째는 반응의 이모지 |
| 맡김 | `push.assigned` | 사람의 이름, 속성의 이름 |
| 자동화 | `push.automation` | 자동화의 이름, 거기에 적은 글 |
| 위에서 글이 비었을 때 | `push.short.<위의 이름>` | 이름만 |
| 제안의 결과, 초대, 권한의 요청과 허락, 멈춘 자동화 | `push.suggestionTaken`, `suggestionLeft`, `invite`, `accessRequest`, `accessGranted`, `automationFailed` | 이름만 |
| 나머지 | `push.other` | 없음 |
| `hidesTitles` 를 켰을 때 | `push.kind.<kind>` | `loc-args` 가 없다. 제목은 `"title-loc-key": "push.app"` |

- 제목이 빈 메모는 `title` 대신 `"title-loc-key": "push.nameless"` 다. `loc-args` 는 늘 셋이고 없는 자리는 빈 글이다.
- **메모의 본문은 싣지 않는다.** 브라우저의 푸시와 달리 Apple 이 읽을 수 있다. 본문에서 부른 것은 부른 사람만 알린다. 그래서 잠긴 메모의 내용도 갈 길이 없다. 댓글이 있는 메모는 잠글 수 없으니 댓글로도 가지 않는다.
- 댓글의 글에서 링크와 서식은 빼고 글자만 싣는다. 파일은 이름만 남는다.
- 리마인더가 바뀌거나, 리마인더가 있는 메모를 휴지통에 넣고 꺼내면 그 뒤의 `armedSeq` 를 알리지 않은 앱에 조용한 푸시(`{ "aps": { "content-available": 1 } }`)를 보낸다. 앱은 `GET /schedules` 를 다시 읽고 다시 건다. 30초를 기다려 한 번에 보내고, 그 뒤 20분 안의 것은 모아서 한 번 보낸다. Apple 이 한 시간에 두세 번을 넘기지 말라고 한다. 그 사이에 새로 생긴 리마인더는 hub 가 제때 알린다.
- 조용한 푸시는 꺼져 있는 기기에 남기지 않는다. Apple 은 앱마다 하나만 맡아 두므로, 남기면 사용자가 볼 알림이 밀려날 수 있다.
- Apple 이 410, `BadDeviceToken`, `DeviceTokenNotForTopic` 으로 답하면 `apns` 를 비운다. 앱이 다음에 열릴 때 다시 알린다.

잠긴 메모는 기기가 암호화하고 연다. hub 는 암호문과 감싼 열쇠만 갖고, 비밀번호는 어떤 요청에도 없다.

- 열쇠는 셋이다. 비밀번호에서 만든 열쇠가 메모 열쇠를 감싸고, 메모 열쇠가 페이지마다의 열쇠를 감싸고, 페이지 열쇠가 본문과 첨부를 암호화한다. 감싼 열쇠는 모두 AES-256-GCM 의 `벡터 12바이트 + 열쇠 32바이트 + 꼬리표 16바이트` 를 base64 로 적은 것이고, 길이가 다르면 400 이다. 암호문도 `벡터 + 글 + 꼬리표` 다. 덧붙이는 데이터(AAD)는 페이지의 `id` 로 한다.
- `POST /vault` 는 `{ "id", "derivation": { "algorithm": "PBKDF2-SHA256", "iterations", "salt" }, "wrappedKey", "recoveryKey", "hint" }` 를 받는다. 횟수는 60만 이상, 소금은 16~64바이트다. `recoveryKey` 는 같은 메모 열쇠를 복구 키로 감싼 것이다. 이미 있으면 409 `MEMO_VAULT_EXISTS` 다.
- `GET /vault` 의 답은 `{ "keys": [...] }` 다. 지금의 열쇠(`isCurrent`)가 먼저이고, 재설정하기 전의 열쇠는 여는 메모가 남아 있을 때만 온다. `pageCount` 가 그 수다.
- `PATCH /vault` 는 비밀번호를 바꾼다. 메모 열쇠는 그대로이고 새 비밀번호로 다시 감싼 것만 보내므로 메모를 다시 암호화하지 않는다. 읽은 `revision` 을 함께 보내고, 다른 기기가 먼저 바꿨으면 409 `MEMO_CONFLICT` 다. `recoveryKey` 를 빼면 복구 키는 그대로다.
- 열쇠가 바뀌면 `/changes` 의 `settings` 가 온다. 그때 `GET /vault` 를 다시 부른다.
- `POST /pages/{id}/lock` 은 `{ "encryption": { "keyId", "wrappedKey" }, "revision", "content", "fileIds" }` 다. `revision` 은 암호화한 본문의 번호이고, 그 사이에 누가 썼으면 412 `MEMO_STALE_DOCUMENT` 다. 화면은 다시 받아 암호화한다. 첨부는 먼저 암호화해 새 파일로 올리고(`name` 은 뜻 없는 말로, `mimeType` 은 `application/octet-stream`) 그 id 를 `fileIds` 에 넣는다. 진짜 이름과 형식은 암호화한 본문에 둔다.
- 잠그는 순간 hub 는 본문, 조각, 블록, 링크, 검색 글, 색인, 버전, 본문의 리마인더를 지운다. 다른 곳에서 쓰지 않는 원래 첨부도 바로 지운다.
- 잠긴 페이지의 `encryption` 은 비어 있지 않고, `GET /pages/{id}/document` 는 `{ "revision", "encryption", "content" }` 를 준다. `PUT /pages/{id}/document` 는 `{ "content", "fileIds" }` 이고, `encryption` 을 함께 보내면 페이지 열쇠를 바꾼다. 옛 열쇠로 잠근 메모를 지금의 열쇠로 옮길 때 쓴다.
- 412 를 받으면 새것을 받아 기기에서 풀고 합친 뒤 다시 보낸다. 잠그기 전에 떨어져 있던 기기가 조각을 보내면 409 `MEMO_PAGE_LOCKED` 다. 이때도 받아서 풀고, 못 보낸 조각을 더해 `PUT` 으로 보낸다.
- `POST /pages/{id}/unlock` 은 `{ "revision", "schemaVersion", "update" }` 다. `update` 는 본문 전체를 담은 Yjs 의 조각이다.
- 제목, 아이콘, 표지, 데이터베이스의 값은 잠기지 않는다. 태그가 있거나, 자신이나 위의 폴더를 배포했거나, 빠른 메모나 템플릿이면 409 `MEMO_CANNOT_LOCK` 이다. 배포한 폴더 안으로 옮긴 잠긴 메모는 방문자에게 보이지 않는다. 블록, 마크다운, 복제, 버전, 배포는 409 `MEMO_PAGE_LOCKED` 다.
- `POST /vault/reset` 은 로그인한 지 10분이 지났으면 403 `MEMO_SIGN_IN_AGAIN` 이다.

가져오기와 내보내기는 화면이 한다. hub 는 여러 페이지를 한 번에 받고 준다.

- `POST /pages/import` 는 `{ "pages": [...] }` 다. 하나하나는 `POST /pages` 와 같고 `createdAt`, `updatedAt` 을 더 받는다. 위의 폴더가 아래보다 먼저 와야 한다. `id` 를 화면이 정해 두면 서로를 가리키는 링크(`[제목](/app/p/{id})`)가 같은 묶음이나 먼저 보낸 페이지로 이어진다. 본문은 하나에 1MiB, 요청은 8MiB 까지다.
- 답은 `{ "seq", "results": [{ "id", "status": "created" }] }` 이고 순서가 같다. 거절된 것은 `"rejected"` 와 `error` 이고 나머지는 만들어진다. 같은 요청을 다시 보내면 `created` 가 다시 온다.
- 첨부는 `POST /files/prepare` 로 먼저 올리고 본문에 `/app/f/{id}` 로 적는다. 표는 `POST /sources/{id}/csv` 로 넣는다.
- `POST /pages/export` 는 `{ "ids": [...] }` 다. 답의 `items` 는 `{ "page", "markdown", "fileIds", "values" }` 이고, 글이 4MiB 를 넘으면 나머지 id 가 `remainingIds` 에 온다. 없는 것은 `missingIds` 다. 본문이 없거나 잠긴 페이지는 `markdown` 이 `null` 이다. 잠긴 메모는 화면이 열어서 넣는다.

앱의 로그인은 이렇게 한다. hub 의 사이트를 여는 앱이면 메모가 아니어도 쓸 수 있다.

1. 앱이 43자 이상의 무작위 값(`verifier`)을 만들고 SHA-256 을 base64url 로 적은 것(`challenge`)을 시스템 브라우저에 넘긴다.
2. 로그인한 브라우저의 화면이 `POST /api/auth/app/start` 에 `{ "challenge" }` 를 보낸다. 답은 `{ "code", "expiresAt" }` 다. 화면이 코드를 붙여 앱의 주소를 연다.
3. 앱의 webview 가 `POST /api/auth/app/exchange` 에 `{ "code", "verifier" }` 를 보낸다. 새 세션의 쿠키가 온다. 브라우저의 세션과 따로라서 하나만 로그아웃할 수 있다.

코드는 60초 동안 한 번만 된다. `verifier` 가 틀린 시도에도 코드는 없어진다. 그 사이에 브라우저가 로그아웃하거나 세션이 끊겨도 400 `INVALID_CODE` 다. 관리자가 다른 사용자로 보고 있을 때는 코드를 받을 수 없다(403).

### 공유와 댓글

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /pages/{id}/access` | 내 역할 `role`, 주인 `owner`, 물려받는지 `inherits`, 함께 보는 사람 `members`. 관리하는 사람에게는 초대 `invites` 와 요청 `requests` 도 | read | H15 |
| `PUT /pages/{id}/access/{userId}` | 역할 바꾸기. `{ "role": "editor" }`. `none` 은 위에서 물려받은 것을 막는다 | share | H15 |
| `DELETE /pages/{id}/access/{userId}` | 빼기. 본인을 빼면 나가기고 관리자가 아니어도 된다 | share | H15 |
| `PUT /pages/{id}/inheritance` | 물려받기 켜고 끄기. `{ "inherits": false }` | share | H15 |
| `POST /pages/{id}/invites` | 초대. `email`, `role`, `expiresAt`. `email` 이 없으면 링크다. `token` 은 이 답에만 있다 | share | H15 |
| `DELETE /invites/{id}` | 초대 거두기. 초대받은 사람이 부르면 거절이다 | share | H15 |
| `GET /invites` | 나에게 온 초대. `title`, `icon`, `kind`, `role`, `from` | 없음 | H15 |
| `POST /invites/accept` | 초대 받아들이기. 링크로 왔으면 `token`, 목록에서 골랐으면 `id`. 답은 `{ "pageId", "role" }` | 없음 | H15 |
| `POST /pages/{id}/access-requests` | 접근 요청. `role`, `message`. 페이지가 없어도 204 다 | 없음 | H15 |
| `POST /access-requests/{id}` | 받아들이면 `{ "role": "viewer" }`, 거절하면 `{ "role": null }` | 없음 | H15 |
| `GET /pages/{id}/threads` | 댓글과 수정 제안. `state`(`open`, `resolved`, `all`), `cursor`, `limit`. 오래된 것부터 | read | H16 |
| `POST /pages/{id}/threads` | 대화 시작하기 | write | H16 |
| `GET /threads/{id}` | 대화 하나. 댓글로 가는 링크를 열 때 | read | H16 |
| `PATCH /threads/{id}` | 해결과 다시 열기 `{ "isResolved" }`, 제안을 받아들이거나 거절 `{ "outcome": "accepted" }` | write | H16 |
| `DELETE /threads/{id}` | 대화를 통째로 지우기 | delete | H16 |
| `POST /threads/{id}/comments` | 답글 `{ "id", "text" }` | write | H16 |
| `PATCH /comments/{id}` | 내 댓글 고치기 `{ "text" }` | write | H16 |
| `DELETE /comments/{id}` | 내 댓글 지우기. 관리하는 사람은 남의 것도 지운다 | delete | H16 |
| `PUT /comments/{id}/reactions/{emoji}`, `DELETE` | 반응 | write | H16 |
| `PUT /pages/{id}/publication`, `DELETE` | 배포하기와 설정, 그만두기. 설정은 통째로 바꾼다. `slug` 만 없으면 그대로다 | share | H17 |
| `GET /publications`, `GET /publications/slug-check?slug=` | 내가 배포한 것 모두, 쓸 수 있는 주소인지 | read | H17 |
| `GET /public` | 검색 엔진에 보이기로 한 것의 `slug` 와 `updatedAt`. `sitemap.xml` 을 만들 때 쓴다 | 없음 | H17 |
| `GET /public/{slug}`, `GET /public/{slug}/pages/{id}` | 배포한 페이지. **로그인 없이** 부른다. `ETag` 가 있다 | 없음 | H17 |
| `POST /public/{slug}/query/{viewId}` | 배포한 데이터베이스의 보기. 조건을 더할 수만 있다 | 없음 | H8-2 |
| `GET /public/{slug}/files/{fileId}` | 첨부. 5분짜리 주소로 보낸다 | 없음 | H17 |
| `POST /public/{slug}/views` | 배포한 페이지를 열었다고 알리기. `{ "pageId" }`, 뿌리면 비운다. 언제나 202 다 | 없음 | H17 |
| `GET /pages/{id}/views?days=` | 날마다 열린 수. 주인만 본다 | read | H17 |
| `POST /public/{slug}/duplicate` | 내 메모로 복제. 로그인이 필요하고 배포한 사람이 허용했을 때만 | write | H17 |

함께 보는 메모는 이렇게 다룬다.

- 역할은 `viewer`, `commenter`, `content_editor`, `editor`, `manager` 이고 주인은 `owner` 다. 뜻은 `design.md` 6절에 있다.
- `GET /pages?view=shared` 는 내가 공유한 것과 공유받은 것이다. 남의 것에는 답의 `shares` 에 `{ "<페이지 id>": { "role", "owner" } }` 가 있다. `parentId` 로 부른 목록도 같다. `GET /pages/{id}` 에는 `share` 가 있다. 내 페이지에는 없다.
- 페이지마다 `isShared` 가 있다. 그 페이지에 직접 초대한 사람이 있으면 참이다. 하위 페이지는 거짓이고 화면이 나무를 보고 알린다. `isPublished` 와 같다.
- `members` 하나는 `id`, `name`, `image`, `role`, `pageId`, `pageTitle`(어디서 받은 권한인지), `isInherited`, `createdAt` 이다. `email` 은 관리하는 사람에게만 준다. `pageId` 를 볼 수 없으면 `null` 이다.
- 여럿이면 가장 넓은 역할이 이긴다. 위에서 받은 것보다 좁게 바꾸려 하거나 위에서만 받은 사람을 빼려 하면 409 `MEMO_ACCESS_INHERITED` 다. 위의 폴더에서 바꾸거나 `none` 으로 막는다.
- 초대는 링크가 7일, 이메일이 30일 뒤에 끝난다. `expiresAt` 으로 1년까지 정한다. 이메일로 한 초대는 한 번만 쓸 수 있다. 다른 계정으로 열면 403 `MEMO_INVITE_FOR_OTHER` 다. 끝났거나 없으면 404 `MEMO_INVITE_NOT_FOUND` 다. 이미 함께 보는 사람이 받아들이면 넓은 역할이 남는다.
- 초대 링크의 주소는 화면이 정한다. `token` 은 `#` 뒤에 넣는다. 서버의 기록에 남지 않는다.
- 받은 알림의 `kind` 는 `invite`(`data` 에 `inviteId`, `title`, `role`, `from`)와 `access_request`(`requestId`, `title`, `role`, `from`)다. 요청이 받아들여지면 부탁한 사람에게 `access_request` 가 `isGranted` 와 함께 간다. 거절은 알리지 않는다.
- 공유받은 데이터베이스도 같은 주소를 쓴다. 보기는 `viewer`, 행과 값은 `content_editor`, 속성과 보기의 구조는 `editor` 부터다. 막은 행은 조회와 계산에서 빠진다.
- 관계가 볼 수 없는 데이터베이스를 가리키면 그 행의 제목은 나오지 않는다. 그런 데이터베이스로 가는 관계나 그것을 읽는 수식과 롤업은 받은 사람이 만들 수 없다(403). 주인이 만들어 둔 수식과 롤업의 결과는 보인다.
- 찾기, 태그, AI 질문, 내 할 일은 내 공간만 본다. 공유받은 것을 찾는 일은 기기가 받아 둔 사본으로 화면이 한다.
- `/mutations` 에 내 것과 남의 것을 섞어 보내도 된다. 답의 `seq` 는 언제나 내 공간의 번호다.
- `POST /files/prepare` 에 `pageId` 를 주면 그 페이지의 주인에게 올린다. 남의 페이지에 넣을 첨부는 꼭 준다.

댓글과 수정 제안은 이렇게 다룬다. `viewer` 는 읽기만 하고 `commenter` 부터 쓴다.

```json
{
    "id": "4c1f...",
    "blockId": "b2...",
    "anchor": { "quote": "두 팩", "start": "...", "end": "..." },
    "comment": { "id": "77d0...", "text": "[@김서연](/app/u/u1) 한 팩이면 되지 않나요?" }
}
```

- 자리는 셋 가운데 하나다. `blockId` 는 블록, `anchor` 를 더하면 그 블록의 글자, `propertyId` 는 행의 속성이다. 모두 없으면 페이지 전체다. `start` 와 `end` 는 Yjs 의 상대 위치를 base64 로 적은 것이고 없어도 된다. 자리를 찾지 못하면 화면은 `quote` 로 찾고, 그래도 없으면 "원래 글이 지워짐" 으로 보인다.
- 글은 마크다운이고 10,000자까지다. 사람을 부르면 `[@이름](/app/u/<사용자 id>)`, 모두는 `/app/u/all`, 첨부는 `/app/f/<id>` 다. 첨부는 `POST /files/prepare` 에 `pageId` 를 넣어 올린 것이다. 올리기는 `editor` 부터다.
- 답은 언제나 대화 전체다. `id`, `pageId`, `kind`, `blockId`, `propertyId`, `anchor`, `suggestion`, `outcome`, `author`, `resolvedAt`, `resolvedBy`, `createdAt`, `comments`(`id`, `author`, `text`, `reactions`, `editedAt`, `createdAt`)가 있다. 계정이 없어진 사람은 `null` 이다. 반응은 `{ "emoji", "people" }` 이다.
- 마지막 댓글을 지우면 대화도 없어진다. 제안은 댓글이 없어도 남는다. 지운 댓글이 들어 있던 알림도 함께 지운다.
- 폴더에는 쓸 수 없다(422 `MEMO_PAGE_HAS_NO_TEXT`). 잠긴 메모에도 쓸 수 없고, 댓글이 있는 메모는 잠글 수 없다. 배포한 페이지에는 나오지 않는다.

수정 제안은 `suggestion` 을 넣은 대화다. 댓글은 없어도 된다.

| `type` | 넣는 것 | 하는 일 |
| --- | --- | --- |
| `edit` | `text` 나 `markdown` 가운데 하나. `blockId` 는 꼭 | 블록의 글을 바꾸거나 다른 블록으로 바꾼다 |
| `insert` | `markdown`, `position` | 블록을 넣는다. `position` 은 `POST /pages/{id}/blocks` 와 같다 |
| `delete` | 없음. `blockId` 는 꼭 | 블록을 지운다 |

- 제안할 때의 글이 답의 `suggestion.before` 에 있다. 화면은 이것과 새 글을 견주어 지울 글과 넣을 글을 색으로 보인다.
- 받아들이면 hub 가 본문에 적용한다. `editor` 부터 된다. 그 사이에 블록의 글이 바뀌었으면 409 `MEMO_SUGGESTION_STALE` 이고 아무것도 바꾸지 않는다. 같은 요청을 다시 보내도 한 번만 적용한다. 받아들인 것은 되돌리지 않는다. 본문을 이전 버전으로 되돌린다.
- 거절은 고칠 수 있는 사람과 제안한 사람이 한다. `{ "isResolved": false }` 로 거절을 거둔다.

누구에게 알리는지는 이렇다. 말한 사람 자신과 페이지를 볼 수 없는 사람에게는 알리지 않는다.

- 본문에서도 부를 수 있다. `[@이름](/app/u/<사용자 id>)` 링크이고 편집기는 이 주소의 링크를 사람으로 그린다. 새 블록 종류가 아니라서 앞 버전의 앱도 글을 잃지 않는다. 글쓰기가 멈추면 처음 부른 사람에게 `mention` 이 가고 `data` 에 `blockId` 와 `text` 가 있다. 같은 블록을 다시 고쳐도 다시 알리지 않는다. 배포한 페이지에는 이름만 남고 주소는 없다.
- 행의 사람 속성에 새로 넣은 사람에게는 `assigned` 가 간다. `data` 에 `propertyId` 와 속성의 이름 `text` 가 있다. 그 데이터베이스를 볼 수 있는 사람만 넣을 수 있다. 아니면 400 `MEMO_VALUE_INVALID` 다.
- 부른 사람은 `mention`, 그 대화에 있던 사람은 `reply`, 나머지는 `comment`(제안이면 `suggestion`)다. 한 사람에게 하나만 간다. 반응은 댓글을 쓴 사람에게 `reaction` 으로, 제안의 결과는 제안한 사람에게 `suggestion` 으로 `data.outcome` 과 함께 간다.
- `notify` 가 `all` 이면 모두, `replies` 면 내가 있는 대화와 부른 것, `mentions` 면 부른 것만, `none` 이면 아무것도 받지 않는다. 고르지 않았으면 주인은 `all`, 다른 사람은 `replies` 다. 설정 `mutesMentions` 를 켜면 어디서도 부를 수 없다.
- 알림의 `data` 에는 `threadId`, `commentId`, `blockId`, `text`(앞의 200자)가 있고, 누가 했는지는 `actor` 에 있다. 더는 볼 수 없는 페이지의 제목은 `null` 이 된다.
- 대화가 바뀌면 그 페이지를 열어 둔 기기에 `thread` 이벤트(`pageId`, `threadId`)가 간다. 화면은 그 대화를 다시 읽는다. 404 면 지운다. 댓글은 `/changes` 에 들어 있지 않다.

배포한 데이터베이스는 이렇게 보인다.

- `GET /public/{slug}/pages/{id}` 에 데이터베이스면 `views` 와 `sources`, 행이면 `row`(값)와 그 소스가 있다. 본문에 끼운 보기는 그 데이터베이스도 함께 배포한 때만 나온다. 행은 `children` 에 없고 조회로 받는다.
- 보기마다 보이게 한 속성(`isVisible`)과 제목, 묶기와 달력에 쓰는 속성만 나온다. 나머지는 이름도 값도 보내지 않는다. 보기의 조건과 정렬은 hub 가 적용하고 `config` 에서 뺀다.
- 사람은 id 대신 이름으로 준다.
- 조회에는 `filter`, `sorts`, `text`, `groupKeys`, `timeZone`, `limit`, `cursor` 를 보낼 수 있다. `filter` 는 보기의 조건에 더해지고, 보이는 속성으로만 거르고 정렬할 수 있다. 아니면 400 `MEMO_FILTER_INVALID` 다. 숨긴 값을 조건으로 알아내지 못하게 하기 위해서다.
- 파일 속성의 첨부는 그 속성이 보일 때만 열린다.
- 관계의 값에는 함께 배포한 행만 있고, 그 제목이 `related` 에 있다. 수식은 결과만 보이고 식은 보내지 않는다. `email` 은 비어 있다.
- 복제를 허락해도 데이터베이스는 복제하지 않는다. 데이터베이스만 배포했으면 409 `MEMO_CANNOT_COPY` 다.

배포의 설정이다. 모두 없어도 된다.

```json
{
    "slug": "osaka",
    "audience": "anyone",
    "expiresAt": null,
    "includesChildren": true,
    "isIndexed": false,
    "allowsDuplicate": false,
    "showsPath": true,
    "theme": "auto",
    "title": "우리 여행",
    "description": "11월 오사카",
    "imageFileId": null
}
```

- `slug` 는 영어 소문자와 숫자, 낱말 사이의 `-` 로 3~80자다. 정하지 않으면 제목의 영어와 무작위 글자 8자로 만든다. `audience` 는 `anyone` 이나 `signed_in`(hub 에 로그인한 사람)이다. `theme` 은 `auto`, `light`, `dark` 다. `title`, `description`, `imageFileId` 는 주소를 메신저에 붙였을 때 보이는 것이다.
- 페이지마다 `isPublished` 가 있고, `GET /pages/{id}` 에는 배포의 설정 `publication` 이 있다. 하위 페이지는 배포한 페이지에 딸려 보여도 `isPublished` 가 `false` 다. 화면이 나무를 보고 알린다.
- 배포한 페이지의 답은 `site`(설정과 뿌리 페이지), 페이지의 `title`, `icon`, `cover`, `style`, `updatedAt`, `content`, `path`, `children` 이다. `content` 는 편집기의 JSON(`contract/memo/document.json` 의 `content`)과 같은 모양이다. 페이지를 가리키는 블록에는 `title` 이 더 있다.
- 배포하지 않은 페이지를 가리키는 블록과 언급은 답에 없고, 그 페이지로 가는 링크는 글자만 남는다. 모르는 종류의 블록과 리마인더도 없다.
- `ETag` 가 있다. `If-None-Match` 로 물어 그대로면 304 다. 검색 엔진에 보이지 않기로 한 것에는 `x-robots-tag: noindex` 가 있다.
- 로그인한 사람만 보는 페이지를 로그인하지 않고 부르면 401 이다. 없거나 끝났거나 그만둔 것은 404 다.
- 첨부는 302 로 5분짜리 주소에 보낸다. 배포한 페이지의 본문이나 커버에 있는 것만 된다.
- 복제는 `{ "id": "..." }` 를 받는다. 배포에서 보이는 것만 기본 폴더로 복제한다. 첨부는 배포한 사람의 것이라 따라오지 않는다. 답은 `{ "page", "pageCount", "missingFileCount" }` 다. 200장까지다.
- 휴지통에 넣으면 배포도 끝난다. 되돌려도 다시 배포하지 않는다.

배포한 페이지가 날마다 몇 번 열렸는지 센다. 누가 열었는지는 남기지 않는다.

- 방문자의 브라우저가 페이지를 연 뒤 `POST /public/{slug}/views` 를 한 번 보낸다. 페이지를 주는 주소에서는 세지 않는다. 화면의 서버, 검색 엔진, 메신저의 미리 보기도 그 주소를 읽기 때문이다. 주인이 로그인한 채 연 것은 세지 않는다.
- hub 는 1분 동안 메모리에 모았다가 페이지마다 한 번 쓴다. 정기 작업이 아니라 처음 열렸을 때 한 번 기다린다. 서버가 정상으로 끝날 때는 남은 것을 쓰고, 갑자기 끊기면 마지막 1분을 잃는다.
- `GET /pages/{id}/views?days=30` 의 답은 `{ "total": 128, "days": [{ "date": "2026-12-30", "count": 7 }] }` 다. `days` 는 366 까지이고 열린 날만 있다. 날은 주인의 시간대로 나눈다. 하위 페이지는 따로 센다. 남의 페이지면 404, 함께 보는 페이지면 403 이다.

### 웹훅과 자동화

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /webhooks`, `POST`, `PATCH`, `DELETE /webhooks/{id}` | 웹훅. `url`, `events`, `pageId`. 만들 때 `secret` 을 한 번만 준다 | 없음 | H18 |
| `POST /webhooks/{id}/secret` | 비밀 바꾸기. 옛것은 24시간 더 쓴다 | 없음 | H18 |
| `POST /webhooks/{id}/test` | `ping` 보내기. 답의 상태까지 준다 | 없음 | H18 |
| `GET /webhooks/{id}/deliveries`, `POST /webhook-deliveries/{id}/redeliver` | 보낸 기록, 다시 보내기. 기록은 `status`(`waiting`, `sending`, `delivered`, `failed`), `cursor`, `limit` 으로 거른다 | 없음 | H18 |
| `GET /pages/{id}/automations` | 페이지의 버튼, 데이터베이스의 버튼과 자동화 | read | H19 |
| `POST /automations`, `PATCH`, `DELETE /automations/{id}` | 버튼과 자동화 만들기, 고치기, 지우기. 편집 권한이 있어야 한다 | 없음 | H19 |
| `POST /automations/{id}/run` | 버튼 누르기. `{ "pageId" }`(행의 버튼일 때). 누른 사람의 권한으로 한다. 답은 `{ "pageIds" }`(새로 생긴 것) | write | H19 |
| `GET /forms/{viewId}`, `POST /forms/{viewId}/answers` | 양식 보기와 내기. 누구나에게 연 양식은 로그인 없이 | 없음 | H20-2 |

```json
{ "name": "알림", "url": "https://hooks.example.com/memo", "events": ["page.created", "page.updated"], "pageId": null }
```

- `events` 는 `page.created`, `page.updated`, `page.moved`, `page.trashed`, `page.restored`, `page.published`, `page.unpublished` 다. `reminder.due` 는 리마인더가 울릴 때다. `automation.run` 은 웹훅을 고른 버튼과 자동화만 보내고, 여기서 고를 수는 없다. `comment.created` 는 댓글이 달릴 때다. 보내는 모양과 서명은 `features.md` 3절에 있다.
- `pageId` 가 있으면 그 페이지와 하위의 것만 보낸다. 폴더를 휴지통에 넣으면 폴더의 사건 하나만 나간다.
- 만들기와 `secret` 바꾸기의 답에만 `secret` 이 있다. `PATCH` 는 `name`, `url`, `events`, `isActive` 를 바꾼다. 꺼진 웹훅은 `isActive` 로 다시 켠다.
- `test` 는 `ping` 을 바로 보내고 그 기록을 준다. `redeliver` 도 바로 보낸다. `webhook-id` 가 처음과 같다.
- 보낸 기록은 `id`, `event`, `payload`, `status`(`waiting`, `sending`, `delivered`, `failed`), `attempts`, `nextAt`, `responseStatus`, `failure`, `durationMs`, `createdAt` 이다. `cursor` 와 `limit` 을 받는다.
- hub 에 `AI_ENCRYPTION_KEY` 가 없으면 만들 수 없다(`SERVICE_NOT_CONFIGURED`).

웹훅의 주소는 토큰으로 열지 않는다. 새어 나간 토큰 하나로 앞으로의 변화를 계속 받아 볼 수 있게 되기 때문이다. 버튼과 자동화도 같은 까닭으로 화면에서만 만든다. 토큰은 있는 버튼을 누를 수만 있다.

#### 버튼과 자동화

버튼과 자동화는 같은 것이다. `trigger` 가 언제 할지, `actions` 가 무엇을 할지다. 버튼은 누를 때, 자동화는 조건이 맞을 때 한다.

```json
{
  "sourceId": "0c1d...", "viewId": null, "name": "끝낸 날 적기",
  "trigger": { "type": "rows", "on": ["edited"], "propertyIds": ["77aa..."], "filter": { "conditions": [] } },
  "actions": [
    { "type": "set_values", "values": { "9b2e...": { "take": "today" } } },
    { "type": "notify", "to": ["owner", { "property": "51d0..." }], "text": "{title} 끝. {actor}" }
  ]
}
```

| `trigger.type` | 언제 | 칸 |
| --- | --- | --- |
| `button` | 누를 때 | 없음. `pageId` 로 만들면 그 페이지의 버튼, `sourceId` 로 만들면 행마다의 버튼 |
| `rows` | 행이 생기거나 바뀔 때 | `on`(`added`, `edited`), `propertyIds`(비우면 모든 속성. 제목도 속성이다), `filter`(5절의 조건). `viewId` 가 있으면 그 보기에 보이는 행만 |
| `time` | 정한 때마다 | `startsAt`, `timeZone`, `repeat`(예약의 반복과 같다) |

| `actions[].type` | 하는 일 | 칸 |
| --- | --- | --- |
| `set_values` | 그 행 고치기 | `title`, `values` |
| `add_row` | 행 만들기 | `sourceId`, `title`, `values` |
| `add_page` | 페이지 만들기 | `parentId`(없으면 기본 폴더), `title`, `markdown` |
| `edit_rows` | 조건에 맞는 행 고치기. 500개까지 | `sourceId`, `filter`, `values` |
| `archive` | 그 행 보관하기 | 없음 |
| `notify` | 받은 알림과 푸시 | `to`(`owner`, `actor`, `{ "user" }`, `{ "property" }`), `text`. 그 페이지를 볼 수 없는 사람에게는 가지 않는다 |
| `webhook` | 등록한 웹훅에 `automation.run` 보내기 | `webhookId` |
| `confirm`, `open`, `insert` | 버튼에서만. 화면이 한다: 묻기(`text`), 주소 열기(`address`), 본문에 넣기(`markdown`, `place`) | hub 는 건너뛴다 |

- `values` 의 값은 다른 곳의 값과 같거나, `{ "take": "today" | "now" | "actor" | "row" }` 이거나, `{ "formula": "..." }` 다. `null` 은 비운다. 수식은 그 행의 속성을 읽고, 답이 속성에 맞지 않으면 비운다. 상태와 선택은 선택지의 이름으로 맞춘다.
- `title` 과 `text` 에는 `{title}`, `{actor}`, `{today}` 를 쓸 수 있다.
- **권한.** 버튼은 누른 사람의 권한으로, 자동화는 마지막으로 내용을 고친 사람(`createdBy`)의 권한으로 한다.
- **모으기.** 행의 변화는 3초 동안 모았다가 한 번에 본다. 그사이에 되돌린 것은 바뀐 것으로 치지 않는다. 한 번에 행 100개까지 한다.
- **이어지지 않기.** 자동화가 고친 것은 다른 자동화를 부르지 않는다. 버튼을 눌러 고친 것은 부른다.
- **멈추기.** 할 수 없는 일이 생기면(권한이 없거나, 지워졌거나, 값이 맞지 않거나) `isActive` 를 끄고 `failure` 에 까닭을 남기고 만든 사람에게 알린다. 까닭은 `{ at, error: { code } }` 이고, 볼 수는 있지만 고칠 권한이 없으면 `MEMO_NOT_ALLOWED`, 볼 수 없거나 지워졌으면 `MEMO_PAGE_NOT_FOUND` 다. `PATCH` 로 `isActive` 를 켜면 다시 한다. 앞에서 이미 한 동작은 되돌리지 않는다.
- 편집 이력에는 `source` 가 `automation`, `tokenName` 이 자동화의 이름으로 남는다.
- 버튼 속성은 종류가 `button` 이고 `config.automationId` 에 버튼의 id 가 있다. 값이 없고, 거르거나 정렬할 수 없다. 본문의 버튼은 `/app/b/<버튼의 id>` 로 가는 링크다. 화면이 버튼 모양으로 보이고, 누르면 `run` 을 부른다.
- 한 페이지나 데이터베이스에 50개, 하나에 동작 20개까지다. 복제한 페이지와 데이터베이스에는 따라가지 않는다.
- 서버가 꺼지는 순간에 모으고 있던 변화는 끄기 전에 처리한다. 갑자기 멈추면 그 3초 안의 것은 놓친다.

### AI 질문

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `GET /rag/settings`, `PUT /rag/settings` | 색인을 만드는 곳 `indexer`(`server`, `device`, 끄면 `null`), 색인의 진행, RAG 서버가 마지막으로 연결된 시각. 끄면 벡터를 지운다 | read, 없음 | H22 |
| `GET /embeddings/pending?limit=`, `PUT /embeddings` | 컴퓨터의 앱이 자기 메모를 색인할 때. 답과 본문은 아래 두 주소와 같다. `device` 로 정하지 않았으면 409 | 없음 | H22 |
| `POST /rag/work` | RAG 서버가 일을 받는다. 25초까지 기다린다 | `all:memo:index` | H22 |
| `PUT /rag/results` | RAG 서버가 벡터를 올린다. 해시가 다르면 `stale` 로 알려 준다 | `all:memo:index` | H22 |
| `GET /rag/model`, `PUT /rag/model` | hub 가 쓰는 모델과 바꿀 모델. 관리자만 | `all:memo:write` | H22 |
| `POST /passages` | 질문에 맞는 조각과 출처. `{ query, scope?, limit, vector? }`. 답의 `usedVectors` 가 거짓이면 글자로만 찾은 것이다. AI 를 부르지 않는다 | read | H22 |
| `GET /asks`, `POST /asks`, `PATCH`, `DELETE /asks/{id}` | 대화. `title`, `scope`. 제목을 정하지 않으면 첫 질문이 제목이다 | 없음 | H23 |
| `GET /asks/{id}/messages` | 질문과 답, 출처 | 없음 | H23 |
| `POST /asks/{id}/messages` | 묻기. `{ content, provider, modelId }`. 답은 SSE 로 온다: `sources`, `delta`, `done` | 없음 | H23 |
| `POST /asks/{id}/prompt` | 로컬 LLM 에 줄 글과 출처. `{ content }`. 기기가 이것으로 직접 부른다 | 없음 | H23 |
| `POST /asks/{id}/answers` | 로컬 LLM 의 답을 저장한다. `{ question, content, modelId, sources }`. 번호를 확인한다 | 없음 | H23 |

- `scope` 는 `{ "pageIds": [...], "filter": {...} }` 다. 둘 다 없어도 되고, `filter` 는 5절의 조건과 같다. 폴더, 태그, 기간은 `filter` 로 적는다.
- 조각의 답은 `pageId`, `pageTitle`, `blockId`(시작하는 블록), `content` 다. 맞는 순서대로 12개, 많으면 50개까지 준다.
- `vector` 는 hub 의 모델을 직접 돌리는 기기가 질문의 벡터를 넣는 자리다. 모양은 RAG 서버가 올리는 것과 같다.

- `sources` 사건은 `{ "usedVectors", "coverage", "sources" }` 다. 출처 하나는 `number`, `pageId`, `pageTitle`, `blockId`, `quote`(앞 300자)다. `delta` 는 `{ "text" }`, `done` 은 저장된 답이다. 도중에 실패하면 `error` 가 오고 아무것도 저장하지 않는다.
- `delta` 를 이어 붙인 글에는 없는 번호가 있을 수 있다. `done` 의 `content` 로 바꿔 보인다. `done` 의 `sources` 에는 답이 실제로 단 번호만 있다.
- `scope` 가 `pageIds` 하나뿐이면 질문의 말로 고르지 않고 그 메모를 앞에서부터 읽는다. "이 메모 요약해 줘" 처럼 본문에 없는 말로 물어도 된다. 합해서 24,000자까지다. 더 긴 메모는 18,000자까지를 앞에서 읽고, 나머지는 질문에 맞는 뒤쪽의 조각으로 채운다.
- `coverage` 는 AI 가 읽은 정도다. `found` 는 여러 메모에서 찾은 조각, `whole` 은 메모 하나의 전부, `cut` 은 너무 길어 앞부분과 질문에 맞는 조각만이다. `cut` 이면 화면이 일부만 읽었다고 알린다. AI 도 요약처럼 전부가 필요한 질문에는 일부만 읽었다고 먼저 말한다. `whole` 이면 찾은 것이 아니므로 `usedVectors` 가 거짓이어도 글자로만 찾았다고 알리지 않는다.
- 찾은 것이 없으면 AI 를 부르지 않고 "메모에서 찾지 못했습니다." 로 답한다. `prompt` 의 `messages` 는 이때 비어 있다.
- `prompt` 의 답은 `system`, `messages`(`role`, `content`), `usedVectors`, `coverage`, `sources` 다. 기기는 받은 `sources`, `usedVectors`, `coverage` 를 `answers` 에 그대로 돌려준다.
- 저장된 답에도 `usedVectors` 와 `coverage` 가 있다. 2026-12-30 앞의 답에는 없다.
- 앞의 질문과 답 10개까지를 함께 보내므로 "그럼 언제?" 처럼 이어 물을 수 있다. 한 대화에 질문과 답이 400개까지다.
- 출처의 페이지를 지우거나 휴지통에 넣으면 `pageTitle` 과 `quote` 가 `null` 이다.
- 질문과 `prompt` 는 합해서 1분에 20회까지다.

AI 의 연결은 있는 주소를 쓴다: `GET`, `POST /api/ai/providers`, `GET /api/ai/{provider}/models`. H21 뒤에는 Codex 의 `credentials` 가 `{ "apiKey": "..." }` 도 받는다. 로컬 LLM 의 주소와 키는 hub 에 보내지 않는다.

### 관리

| 주소 | 하는 일 | 권한 | 단계 |
| --- | --- | --- | --- |
| `GET /api/admin/memo/usage` | 사용자마다의 페이지 수, 첨부의 용량 | admin. 토큰은 `all:memo:read` | H6 |

## 3. 바꾸기 묶음

오프라인에서 쌓은 것과 여러 개를 한 번에 고치는 것은 `POST /mutations` 로 보낸다. 페이지 하나만 고치는 주소와 같은 서비스 코드를 부른다.

```json
{
  "mutations": [
    { "id": "0d6b...", "type": "page.create", "page": { "id": "6a1f...", "kind": "page", "parentId": "9c20...", "position": "a1", "title": "여행 준비" } },
    { "id": "51e2...", "type": "page.update", "pageId": "9c20...", "changes": { "title": "2027 여행" } },
    { "id": "8f0a...", "type": "page.move", "pageId": "77bd...", "parentId": "9c20...", "position": "a2" },
    { "id": "c3d4...", "type": "value.set", "pageId": "6a1f...", "values": { "31aa...": { "date": { "from": "2027-02-03", "to": null } } } }
  ]
}
```

```json
{
  "success": true,
  "data": {
    "seq": 1842,
    "results": [
      { "id": "0d6b...", "status": "applied" },
      { "id": "51e2...", "status": "applied" },
      { "id": "8f0a...", "status": "rejected", "error": { "code": "MEMO_PAGE_NOT_FOUND", "message": "페이지를 찾을 수 없습니다" } },
      { "id": "c3d4...", "status": "applied" }
    ]
  }
}
```

이미 받은 `id` 가 다시 오면 다시 하지 않고 처음의 결과를 그대로 준다.

하나가 거절돼도 나머지는 적용한다. 며칠 떨어져 있던 기기의 바꾸기 하나 때문에 모두를 잃지 않게 하기 위해서다. 앞의 것이 거절돼 뒤의 것이 뜻을 잃으면 뒤의 것도 저절로 거절된다. DB 오류처럼 다시 하면 되는 실패는 전체를 되돌리고 5xx 를 준다.

바꾸기의 종류: `page.create`, `page.update`, `page.move`, `page.trash`, `page.restore`, `page.favorite`, `page.archive`, `page.unarchive`, `tag.update`, `file.attach`, `file.update`, `value.set`, `relation.change`, `view.update`, `preference.set`, `settings.update`. 지금은 `page.` 으로 시작하는 것과 `value.set`, `relation.change`(`pageId`, `values`), `view.update`(`viewId`, `changes`), `preference.set`(`viewId`, `preference`)이 있고 나머지는 그 기능의 PR 에서 더한다. 공유, 잠금, 데이터베이스의 구조, 완전히 지우기는 넣지 않는다. 연결된 상태에서만 한다.

## 4. 바뀐 것 받기와 실시간

```
GET /api/memo/changes?cursor=eyJzcGFjZXMi...
```

```json
{
  "success": true,
  "data": {
    "pages": [{ "id": "6a1f...", "revision": 4, "seq": 1839, "title": "여행 준비", "documentRevision": 12, "snippet": "여권 확인", "digest": { "taskCount": 5, "doneCount": 2, "fileCount": 1, "imageId": "c0a8..." } }],
    "values": { "6a1f...": { "77aa...": { "status": "c1..." } } },
    "sources": [],
    "views": [],
    "deleted": [{ "entity": "page", "id": "77bd..." }],
    "nextCursor": "eyJzcGFjZXMi...",
    "hasMore": false
  }
}
```

`digest` 는 할 일과 끝낸 할 일, 첨부의 수와 첫 그림이다. 하나도 없거나 잠긴 페이지는 `null` 이다. `snippet` 과 함께 바뀌고 페이지를 주는 모든 답에 있다.

`values` 는 `pages` 에 있는 행의 값이고 값이 하나도 없는 행은 없다. `sources` 는 구조가 바뀐 소스를 통째로 준다. `views` 는 바뀐 보기와 나의 `preference` 다. `deleted` 의 `entity` 는 `page`, `source`, `view` 다. 데이터베이스를 완전히 지우면 페이지만 알리므로, 화면은 그 안의 소스와 보기도 함께 지운다. 소스를 완전히 지울 때 그 소스의 보기도 같다. 커서는 어디까지 받았는지를 담은 글자다. 화면은 뜻을 읽지 않는다. 내 공간의 번호와, 메모를 함께 보는 사람마다의 번호가 들어 있다. 고쳐서 보내도 볼 수 있는 것만 나오므로 서명하지 않는다. 본문은 페이지의 `documentRevision` 이 올라간 것으로 알린다. 목록에 보일 글의 앞부분 `snippet` 은 2초쯤 뒤에 한 번 더 온다. 화면이 열어 두었거나 오프라인에 두기로 한 것만 `document` 로 받는다.

공유받은 메모의 변화는 `received` 에 사람마다 하나씩 온다. 내 것을 다 받은 뒤(`hasMore` 가 거짓이 되기 직전)부터 온다. 없으면 칸도 없다.

```json
{
  "received": [
    {
      "spaceId": "0b6e...",
      "owner": { "id": "u1...", "name": "김서연", "image": null },
      "isReset": false,
      "pages": [{ "id": "91c2...", "title": "오사카", "parentId": "77aa..." }],
      "roles": { "91c2...": "editor" },
      "values": {}, "sources": [], "views": [],
      "removed": ["5d10..."]
    }
  ],
  "leftSpaceIds": []
}
```

- `isReset` 이 참이면 화면은 그 `spaceId` 의 것을 모두 지우고 새로 담는다. 처음 공유받았을 때와, 역할이나 볼 수 있는 범위가 바뀌었을 때다. 어떤 페이지를 잃었는지는 따로 알리지 않는다.
- `removed` 는 주인의 휴지통에 들어간 페이지다. 화면은 그 아래의 것도 함께 지운다. 되돌리면 `pages` 로 다시 온다.
- `leftSpaceIds` 는 이제 아무것도 볼 수 없는 공간이다. 사본을 모두 지운다.
- 주인의 다른 메모가 바뀐 것은 어디에도 나오지 않는다. 태그, 설정, 리마인더도 주인의 것은 오지 않는다.

SSE 의 이벤트:

| 이벤트 | 내용 |
| --- | --- |
| `changed` | `seq`. 공간의 새 번호다. 가진 것보다 크면 화면이 `/changes` 를 부른다. 연결하면 지금의 번호가 먼저 온다 |
| `document` | `pageId`, `revision`, `schemaVersion`, `update`(base64). 열어 둔 페이지에 쓴 조각이다. `schemaVersion` 이 화면이 아는 것보다 높으면 고치기를 멈추고 새로 연다 |
| `thread` | `pageId`, `threadId`. 열어 둔 페이지의 댓글이 바뀌었다 |
| `shared` | `ownerId`, `seq`. 나와 함께 보는 메모가 있는 사람의 공간이 바뀌었다. 화면이 `/changes` 를 부른다. 내가 볼 수 없는 것이 바뀌었으면 답이 비어 있다 |
| `presence` | `userId`, `clientId`, `pageId`, `state`. 같은 페이지를 보는 곳과 커서. `userId` 는 hub 가 넣으므로 이름을 속일 수 없다. `state` 가 `null` 이면 떠났다 |
| `notification` | 받은 알림이 왔거나(`notificationId`) 다른 기기에서 읽었다. 목록을 다시 받는다 |
| `calendar` | 내 캘린더가 바뀌었다. 캘린더 앱이나 휴대폰에서 고친 것도 온다. 보이는 기간의 일정과 연결을 다시 받는다 |
| `connected` | `pageId`. 이 페이지에 무엇을 잇거나 끊었다 |
| `bye` | 서버가 닫는다. 1초에서 5초 사이의 무작위 시간 뒤에 다시 연다 |

```
GET /api/memo/events?pages=6a1f...,77bd...&clientId=0d6b...
```

- `pages` 는 열어 둔 페이지 20개까지다. 여는 페이지가 바뀌면 다시 연결한다. 남의 페이지를 적어도 오는 것이 없다.
- 볼 수 있는 것이 바뀌면 hub 가 `bye` 를 보내고 끊는다. 다시 연결하면 `pages` 가운데 볼 수 있는 것만 온다.
- `clientId` 는 탭마다 만든 UUID 다. 자기가 보낸 `presence` 는 돌아오지 않는다. 자기가 쓴 `document` 는 돌아오지만 Yjs 가 이미 있는 것으로 보고 넘긴다.
- 놓친 것은 다시 보내지 않는다. 너무 느려서 64개가 밀린 기기는 끊는다. 다시 연결하면 `changed` 의 번호로 놓친 것을 안다. 열어 둔 본문은 `GET document` 로 맞춘다.
- 한 사람이 20곳까지 듣는다. 더 열면 가장 오래된 연결이 끊긴다.
- `POST /presence` 의 본문은 `clientId`, `pageId`, `state`(4KB까지, base64) 다. 답의 `heardBy` 가 0이면 같은 페이지를 보는 곳이 없다. 나중에 연 곳은 앞의 것을 모르므로 화면이 15초마다 다시 보내고, 30초 동안 오지 않은 것은 지운다.
- `EventSource` 는 쿠키를 보내려면 `withCredentials` 가 필요하다. 5분마다 세션을 다시 보고, 끝났으면 닫는다. 다시 열면 401 이다. 20초마다 빈 줄을 보내 프록시가 끊지 않게 한다.

## 5. 조건과 정렬

스마트 폴더, 검색, 보기, 자동화, 양식이 함께 쓴다.

```json
{
  "match": "all",
  "conditions": [
    { "field": "tag", "operator": "any_of", "value": ["여행", "계획"] },
    { "field": "editedAt", "operator": "within", "value": { "last": 7, "unit": "day" } },
    { "match": "any", "conditions": [
      { "field": "checklist", "operator": "is", "value": "unchecked" },
      { "field": "attachment", "operator": "any_of", "value": ["pdf", "scan"] }
    ] }
  ]
}
```

- 묶음은 3단, 조건은 모두 합해 100개까지다.
- 조건이 하나도 없으면 모든 메모다. 폴더, 휴지통, 보관한 것은 나오지 않는다.
- 답은 `{ "items": [...], "nextCursor": "50" }` 이다. 글로 찾으면 메모마다 맞은 자리의 앞뒤 글 `excerpt` 가 있다. 정렬이 없으면 제목이 맞는 것, 최근에 고친 순이다. 낱말이 여럿이면 모두 있어야 한다.

| 메모의 칸 | 연산자와 값 |
| --- | --- |
| `tag`, `folder`, `linksTo`, `attachment` | `any_of`, `all_of`, `none_of`, `empty`, `not_empty`. 태그는 이름, 폴더와 링크는 페이지의 id, 첨부는 종류(`image`, `video`, `audio`, `pdf`, `scan`, `drawing`, `file`). 폴더는 하위까지 본다 |
| `createdAt`, `editedAt` | `is`, `before`, `after`, `on_or_before`, `on_or_after`, `between`, `within`. 값은 날짜(`2026-12-29`)나 시각 |
| `title`, `text` | `is`, `is_not`, `contains`, `not_contains`, `starts_with`, `ends_with`, `empty`, `not_empty`. `text` 는 제목, 본문, 첨부에서 읽은 글자 모두다 |
| `checklist` | `is` 에 `any`(할 일이 있다), `unchecked`(남은 것이 있다), `checked`(모두 했다) |
| `quickNote`, `pinned`, `favorite`, `readOnly` | `is` 에 `true`, `false` |

macOS 메모의 조건 가운데 `shared`, `mention` 은 H15, `locked` 는 H13 에서 더한다.

데이터베이스의 행에는 속성의 조건을 함께 쓸 수 있다. `{ "propertyId": "...", "operator": "any_of", "value": ["..."] }` 다. 속성의 조건은 데이터베이스의 보기와 조회에서만 된다.

| 속성 | 연산자 |
| --- | --- |
| 제목, 글자, URL, 이메일, 전화 | `is`, `is_not`, `contains`, `not_contains`, `starts_with`, `ends_with`, `empty`, `not_empty` |
| 숫자, 일련번호 | `=`, `!=`, `>`, `<`, `>=`, `<=`, `empty`, `not_empty` |
| 체크박스 | `is` |
| 선택, 다중 선택, 상태 | `any_of`, `all_of`, `none_of`, `empty`, `not_empty`. 값은 선택지의 id 다. 상태는 `group_any_of`, `group_none_of` 도(`todo`, `in_progress`, `complete`) |
| 사람, 만든 사람, 고친 사람 | `any_of`, `all_of`, `none_of`, `empty`, `not_empty`. 값에 `me` 를 쓸 수 있다 |
| 날짜, 만든 시각, 고친 시각 | `is`, `before`, `after`, `on_or_before`, `on_or_after`, `between`, `within`. 날짜는 `empty`, `not_empty` 도 |
| 파일 | `empty`, `not_empty` |
| 관계 | `any_of`, `all_of`, `none_of`, `empty`, `not_empty`. 값은 행의 페이지 id 다 |
| 롤업, 수식 | 결과의 종류에 맞는 것. 목록은 이어 쓴 글자로 본다. 그 소스의 행이 10,000개를 넘으면 422 `MEMO_LIMIT_REACHED` |

- `is_not`, `none_of`, `not_contains`, `!=` 에는 빈 행도 맞는다.
- 날짜의 `side` 로 어느 쪽을 볼지 고른다. `start`(기본), `end`, `any`(시작과 끝 사이 어느 때든). 달력은 `any` 와 `between` 으로 그 달에 걸친 것을 모두 받는다.
- 시각이 없는 날짜는 어디서 보아도 그날이다. 시각이 있는 것은 `timeZone` 의 날짜로 본다.

`within` 은 `{ "last": 7, "unit": "day" }`, `{ "next": 1, "unit": "month" }`, `{ "this": "week" }` 다. 단위는 `day`, `week`, `month`, `year` 이고 오늘을 넣어 센다. "오늘" 은 요청의 `timeZone` 과 설정의 한 주의 시작 요일로 정한다. 정렬은 `[{ "field": "...", "direction": "asc" }]` 이고 10개까지다.

### 데이터베이스의 조회

```json
{
  "viewId": "1b7c...",
  "filter": null,
  "sorts": null,
  "text": null,
  "group": { "propertyId": "aa01...", "by": "month" },
  "subgroup": null,
  "calculations": [{ "propertyId": "bb02...", "function": "sum" }],
  "properties": ["aa01...", "bb02..."],
  "timeZone": "Asia/Seoul",
  "limit": 25,
  "cursor": null
}
```

```json
{
  "count": 31,
  "calculations": [{ "propertyId": "bb02...", "function": "sum", "value": 412000 }],
  "groups": [
    {
      "key": "2027-02-01",
      "count": 28,
      "calculations": [{ "propertyId": "bb02...", "function": "sum", "value": 380000 }],
      "items": [{ "id": "6a1f...", "title": "장보기", "values": { "bb02...": { "number": 12000 } } }],
      "nextCursor": "25"
    }
  ],
  "items": [],
  "nextCursor": null
}
```

- 보내지 않은 칸은 보기의 것을 쓴다. 조건과 정렬은 나만의 것이 있으면 그것을 먼저 쓴다. `viewId` 도 없으면 모든 행을 정한 순서대로 준다.
- 정렬은 `{ "propertyId", "direction" }` 이나 `{ "field": "title" }`(`editedAt`, `createdAt` 도)이다. 빈 행은 어느 방향이든 끝에 온다. 선택지는 선택지의 순서대로다.
- 행의 값은 `properties` 에 적은 것만 준다. 적지 않으면 모두다.
- `text` 는 제목과 글자, 선택지의 이름에서 찾는다.
- 묶는 방법 `by`: `value`(기본. 날짜는 하루), `status_group`, `letter`(첫 글자), `week`, `month`, `year`. 숫자는 `size` 로 구간을 만든다. 파일로는 묶을 수 없다.
- 묶음의 이름 `key` 는 선택지나 사람의 id, 구간의 첫날이나 첫 숫자, 글자, `true` 와 `false` 다. 빈 행의 묶음은 `null` 이고 끝에 온다. 행이 없는 묶음은 주지 않는다. 화면이 선택지를 보고 채운다.
- 선택지가 여럿인 행은 여러 묶음에 나온다.
- 묶으면 `limit` 은 묶음마다의 수이고 기본은 25다. 한 답에는 1,000개까지 담고 나머지는 `nextCursor` 로 안다. 한 묶음을 더 받을 때는 `groupKeys` 에 묶음의 이름(두 번째 묶음까지)과 `cursor` 를 보낸다.
- `count` 는 묶거나 계산할 때만 있다. 그때만 모든 행을 보기 때문이다.
- 계산: `count`, `count_values`, `count_unique`, `count_empty`, `count_not_empty`, `percent_empty`, `percent_not_empty`, `sum`, `average`, `median`, `min`, `max`, `range`, `earliest`, `latest`, `date_range`(일수), `checked`, `unchecked`, `percent_checked`, `count_per_group`, `percent_per_group`(상태가 뜻하는 것마다). 비율은 0부터 1까지고, 셀 것이 없으면 `null` 이다.

## 6. 오류

| 상태 | `code` | 언제 |
| --- | --- | --- |
| 400 | `MEMO_INVALID_UPDATE` | 본문의 조각이 풀리지 않는다. 다시 보내도 같다 |
| 400 | `MEMO_TREE_CYCLE` | 자기 아래로 옮기려 한다 |
| 400 | `MEMO_TREE_TOO_DEEP` | 50단을 넘는다 |
| 400 | `MEMO_FORMULA_INVALID` | 수식이나 롤업이 틀렸거나 스스로를 읽는다. 자리는 `/formulas/check` 로 안다 |
| 403 | `MEMO_ROLE_REQUIRED` | 볼 수는 있지만 이 일은 못 한다 |
| 404 | `MEMO_PAGE_NOT_FOUND` 등 | 없거나 볼 수 없다 |
| 404 | `MEMO_APP_BUILD_NOT_FOUND` | 앱의 그런 버전이 없거나 주소가 끝났다 |
| 409 | `MEMO_APP_BUILD_EXISTS` | 같거나 더 새로운 앱이 이미 있다 |
| 409 | `MEMO_APP_BUILD_INCOMPLETE` | 앱의 파일이 다 올라오지 않았다 |
| 404 | `MEMO_WEATHER_MISSING` | 그때 그곳의 날씨를 Apple 이 모른다 |
| 404 | `MEMO_BLOCK_NOT_FOUND` | 그 id 의 블록이 없거나, 글이나 체크 칸이 없는 블록이다. 없는 제목을 가리켜도 같다 |
| 404 | `MEMO_TEXT_NOT_FOUND` | `find` 의 글이 없다 |
| 409 | `MEMO_TEXT_AMBIGUOUS` | `find` 의 글이 여러 곳에 있다 |
| 404 | `MEMO_FILE_NOT_FOUND`, `MEMO_TAG_NOT_FOUND` | 없는 첨부나 태그 |
| 409 | `MEMO_NO_SMART_FOLDER` | 스마트 폴더가 아닌 것에 조건을 넣었거나, 조건 없이 스마트 폴더를 만들었다 |
| 409 | `MEMO_SMART_FOLDER_IS_NO_PLACE` | 스마트 폴더 안에 넣으려고 했다 |
| 409 | `MEMO_NO_FOLDER`, `MEMO_FOLDER_HAS_FOLDERS` | 스마트 폴더로 바꿀 수 없다 |
| 409 | `MEMO_CONFLICT` | `revision` 이 다르다. 다시 읽고 보낸다 |
| 409 | `MEMO_ID_TAKEN` | 남이 쓰는 id |
| 404 | `MEMO_VERSION_NOT_FOUND` | 없는 버전 |
| 404 | `MEMO_WEBHOOK_NOT_FOUND` | 없는 웹훅이나 보낸 기록 |
| 409 | `MEMO_NOT_IN_TRASH` | 휴지통에 넣지 않은 것을 완전히 지우려 한다 |
| 409 | `MEMO_PAGE_IN_TRASH` | 휴지통의 페이지로 옮기거나 그것을 배포하려 한다 |
| 409 | `MEMO_SYSTEM_FOLDER` | 기본 폴더를 옮기거나 지우거나 이름을 바꾸려 한다 |
| 409 | `MEMO_PAGE_READ_ONLY` | 읽기 전용으로 둔 페이지 |
| 409 | `MEMO_SLUG_TAKEN` | 배포할 주소를 이미 쓴다 |
| 404 | `MEMO_ASK_NOT_FOUND` | 없는 대화다 |
| 409 | `MEMO_OTHER_MODEL` | hub 의 모델이 아닌 모델로 일을 받거나 벡터를 올린다 |
| 409 | `MEMO_INDEXED_ELSEWHERE` | 이 사용자는 기기가 색인하도록 정하지 않았다 |
| 409 | `MEMO_CANNOT_PUBLISH` | 기본 폴더, 스마트 폴더, 템플릿을 배포하려 한다 |
| 404 | `MEMO_SOURCE_NOT_FOUND`, `MEMO_PROPERTY_NOT_FOUND`, `MEMO_OPTION_NOT_FOUND`, `MEMO_VIEW_NOT_FOUND` | 없는 소스, 속성, 선택지, 보기 |
| 400 | `MEMO_FILTER_INVALID` | 속성의 종류에 없는 연산자나 맞지 않는 값, 소스에 없는 속성의 조건 |
| 404 | `MEMO_SCHEDULE_NOT_FOUND`, `MEMO_DEVICE_NOT_FOUND` | 없는 예약이나 기기 |
| 409 | `MEMO_NO_TEMPLATE` | 템플릿이 아니거나, 템플릿으로 바꿀 수 없거나, 템플릿과 함께 쓸 수 없는 것이 있다 |
| 409 | `MEMO_LAST_VIEW` | 데이터베이스의 마지막 보기를 지우려 한다 |
| 400 | `MEMO_VALUE_INVALID`, `MEMO_PROPERTY_CONFIG` | 속성과 맞지 않는 값, 종류와 맞지 않는 설정 |
| 409 | `MEMO_NO_DATABASE`, `MEMO_NO_ROW` | 데이터베이스가 아닌 페이지, 행이 아닌 페이지 |
| 409 | `MEMO_ROWS_ARE_PAGES` | 폴더나 데이터베이스를 행으로 넣으려 한다 |
| 409 | `MEMO_LAST_SOURCE`, `MEMO_TITLE_PROPERTY` | 마지막 소스나 제목 속성을 지우거나 옮기려 한다 |
| 409 | `MEMO_NAME_TAKEN` | 같은 이름의 속성이 있다 |
| 403 | `MEMO_CANNOT_COPY` | 복제를 허용하지 않은 배포다 |
| 409 | `MEMO_EMBEDDING_MODEL_UNUSED` | hub 가 쓰지 않는 모델의 벡터다 |
| 409 | `MEMO_CLIENT_OUTDATED` | 화면의 스키마 버전이 낮다. 읽기만 된다 |
| 409 | `MEMO_DOCUMENT_BEHIND` | 앞의 조각이 빠졌다. `GET document` 의 `stateVector` 뒤의 것을 모두 보낸다 |
| 409 | `MEMO_PAGE_HAS_NO_TEXT` | 폴더의 본문을 읽거나 쓰려 한다 |
| 409 | `MEMO_PAGE_LOCKED` | 잠긴 페이지에 할 수 없는 일 |
| 409 | `MEMO_PAGE_NOT_LOCKED` | 잠기지 않은 페이지에 할 수 없는 일 |
| 409 | `MEMO_CANNOT_LOCK` | 공유하거나 배포했거나, 태그나 댓글이 있거나, 빠른 메모나 템플릿이다 |
| 404 | `MEMO_COMMENT_NOT_FOUND` | 그런 대화나 댓글이 없거나 볼 수 없다 |
| 404 | `MEMO_CONNECTION_NOT_FOUND` | 내가 이은 것이 아니거나 없다 |
| 404 | `MEMO_AUTOMATION_NOT_FOUND` | 그런 버튼이나 자동화가 없거나 볼 수 없다. 꺼진 버튼을 눌렀다 |
| 409 | `MEMO_FORM_CLOSED` | 닫았거나 끝난 양식이다 |
| 409 | `MEMO_SUGGESTION_STALE` | 제안한 뒤에 그 블록의 글이 바뀌었다 |
| 404 | `MEMO_VAULT_NOT_FOUND` | 잠금 열쇠가 없거나 지금의 열쇠가 아니다 |
| 409 | `MEMO_VAULT_EXISTS` | 잠금 비밀번호가 이미 있다 |
| 403 | `MEMO_SIGN_IN_AGAIN` | 다시 로그인한 지 10분이 지났다 |
| 410 | `MEMO_CURSOR_EXPIRED` | 커서를 읽을 수 없거나 서버의 자료를 백업으로 되돌렸다. 처음부터 받는다 |
| 412 | `MEMO_STALE_DOCUMENT` | 잠긴 본문의 `If-Match` 가 다르다 |
| 413 | `MEMO_DOCUMENT_TOO_LARGE` | 조각 1MiB, 문서 5MiB, 블록 10,000개, 200단을 넘는다 |
| 422 | `MEMO_LIMIT_REACHED` | 페이지, 행, 속성의 한도. `fields` 에 한도 |
| 429 | `RATE_LIMITED` 등 | hub 의 공통 규칙 |

용량을 넘은 올리기는 드라이브의 오류를 그대로 쓴다.

## 7. AI 앱이 쓰는 MCP 서버

셸을 쓰지 못하는 AI 앱은 [Model Context Protocol](https://modelcontextprotocol.io) 로 메모를 찾고 쓴다. 주소는 하나다.

| 주소 | 하는 일 | 토큰 | 단계 |
| --- | --- | --- | --- |
| `POST /mcp` | JSON-RPC 메시지 하나. 답은 언제나 JSON 하나다 | read | C1 |
| `GET /mcp` | 405. 따로 여는 스트림은 없다 | read | C1 |

앱에 넣는 것은 주소 `https://api.gumyo.net/api/memo/mcp` 와 머리글 `Authorization: Bearer <API 토큰>` 이다. 토큰은 지금의 API 토큰이고 `own:memo:read`, 고치려면 `own:memo:write`, 휴지통에 넣으려면 `own:memo:delete` 를 준다. `tools/list` 에는 토큰의 권한으로 쓸 수 있는 도구만 나온다.

```bash
claude mcp add --transport http memo https://api.gumyo.net/api/memo/mcp --header "Authorization: Bearer $TOKEN"
```

| 권한 | 도구 |
| --- | --- |
| read | `search_memos`, `find_passages`, `list_memos`, `list_tags`, `read_memo`, `read_database`, `query_rows` |
| write | `create_memo`, `write_quick_note`, `append_to_memo`, `replace_in_memo`, `rewrite_memo`, `update_memo`, `move_memo`, `set_values`, `restore_memo` |
| delete | `trash_memo` |

- 규격 2026-07-28 과, `initialize` 로 시작하는 2025-03-26, 2025-06-18, 2025-11-25 를 받는다. 세션은 없다. 요청마다 토큰을 본다.
- 도구의 답은 빈 칸과 화면에만 쓰는 칸을 뺀 JSON 이다. `read_memo` 는 정보와 본문의 마크다운을 나눠 주고, 긴 글은 40,000자씩 준다.
- 도구가 거절되면 `isError` 와 함께 6절의 코드와 문장을 준다. AI 가 읽고 고쳐 다시 부른다.
- 완전히 지우기, 공유, 배포, 설정은 도구에 없다. 한도는 `/mutations` 와 함께 1분에 120번이고, 토큰의 한도도 따로 센다.
- 편집 이력에는 토큰의 이름이 남는다.
- 주소와 토큰만 넣는 앱에서 된다. OAuth 로그인만 받는 앱에서는 아직 쓸 수 없다.

## 8. 다른 프로그램이 쓰는 예

토큰 `own:memo:read`, `own:memo:write` 로 메모를 만들고 체크 항목을 덧붙인다.

```bash
curl -X POST https://api.gumyo.net/api/memo/pages \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{ "id": "5b0e6a52-0c0e-4f0e-9d53-1f2f5c0c7f11", "kind": "page", "title": "장보기", "markdown": "- [ ] 우유\n- [ ] 달걀" }'

curl -X PATCH https://api.gumyo.net/api/memo/pages/5b0e6a52-0c0e-4f0e-9d53-1f2f5c0c7f11/markdown \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{ "append": "- [ ] 사과" }'
```

AI 에이전트와 스크립트는 CLI(`features.md` 5절)를 쓰는 편이 쉽다. macOS 의 단축어와 iOS 의 단축어는 "URL 내용 가져오기" 동작으로 이 주소를 부르면 된다.
