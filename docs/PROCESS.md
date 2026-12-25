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

범위 밖: `deploy/upload-server`, `deploy/caldav-proxy` (별도 Docker 서비스이고 hub 와 HTTP 로만 통신), `scripts/` 일회성 작업, DB 스키마 변경.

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

도메인별로 다르게 만든 동작:

| 도메인 | 동작 | 이유 |
| --- | --- | --- |
| 공통 | 숫자가 아닌 ID 는 400 | 원본은 경로마다 400·404·500 이 섞여 있다 |
| 공통 | 요청 한도를 본문 검증보다 먼저 센다. 실패한 요청도 한도에 들어간다 | 검사 순서를 미들웨어 → 가드 → 핸들러로 통일 |
| 공통 | 너무 큰 본문은 413 `PAYLOAD_TOO_LARGE` | 원본은 플랫폼이 평문으로 거절 |
| 공통 | API 키의 마지막 사용 시각은 5분 단위로 기록 | 요청마다 쓰지 않기 위해 |
| 인증 | 이메일·비밀번호 로그인, 비밀번호 재설정, 이메일 변경, 탈퇴 경로는 404 | 원본 설정에서 꺼져 있어 실패만 하는 경로다 |
| 인증 | 관리자가 비밀번호를 정하는 요청은 400 `EMAIL_PASSWORD_DISABLED` | 비밀번호로 로그인할 수 없으므로 쓰지 못할 값을 저장하지 않는다 |
| 인증 | 정의된 역할만 줄 수 있다 | 원본은 아무 문자열이나 역할로 저장한다 |
| 인증 | `/api/auth/token` 의 목록·발급이 동작한다 | 원본은 better-auth 가 먼저 받아 항상 404 |
| 블로그 | 이미지 업로드 완료를 업로드 서버 키 없이 부르면 401 | 가드 순서 |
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

원본의 문제이지만 응답이 달라지지 않도록 그대로 둔 것: 반복 일정 펼치기가 `EXDATE` 를 무시한다, CalDAV `PUT` 이 일정 색을 지운다, 남의 구글 계정으로 메일 계정을 만들면 500 이다.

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
| `src/extract` | 가드(`CurrentUser`, `Permitted<자원, 동작>`)와 입력 검증(`ValidJson`). axum extractor 라서 핸들러 인자 순서가 곧 검사 순서다 |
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

값은 배포할 때 사용자가 넣는다. 루트의 `.env.example` 을 `.env` 로 복사해 채우고, 값의 형식과 비웠을 때의 동작은 그 파일의 주석을 따른다. 서버는 `.env` 를 직접 읽지 않으므로 compose 의 `env_file` 이나 `docker run --env-file` 로 넣는다. 이름은 `src/config.rs` 가 읽는 것과 같다. `UPSTREAM_ORIGIN` 은 모든 외부 요청을 가짜 서버로 돌리는 시험용 값이므로 운영에 넣지 않는다. `COOKIE_DOMAIN` 은 새로 생긴 값이다(시험 `.hyns.dev`, 운영 `.gumyo.net`). `TRENDER_WEBHOOK_SECRET` 도 새 값이고 시험과 운영에 서로 다른 값을 넣는다. 비우면 수집 요청이 모두 503 이므로 운영에는 반드시 넣는다. 나머지는 원본과 이름이 같아 값을 그대로 옮긴다. 원본에서 선택이던 `BASE_URL` 과 `BETTER_AUTH_SECRET` 은 필수다.

`AI_ENCRYPTION_KEY`, `BASE_URL`, `BETTER_AUTH_SECRET`, `COOKIE_DOMAIN`, `DATABASE_URL`, `DISCORD_WEBHOOK_URL`, `GDRIVE_ROOT_FOLDER_ID`, `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `KMA_API_KEY`, `MAIL_ENCRYPTION_KEY`, `MONGODB_URI`, `PORT`, `R2_ACCESS_KEY_ID`, `R2_BUCKET`, `R2_CUSTOME_DOMAIN`, `R2_CUSTOM_DOMAIN`, `R2_END_POINT`, `R2_SECRET_ACCESS_KEY`, `SENTRY_DSN`, `SPOTIFY_CLIENT_ID`, `SPOTIFY_CLIENT_SECRET`, `TRENDER_WEBHOOK_SECRET`, `TRUSTED_ORIGINS`, `UPLOAD_SERVER_SECRET`, `UPLOAD_SERVER_URL`, `UPSTREAM_ORIGIN`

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
- 무중단 배포와 되돌리기. 지금은 컨테이너를 교체하는 몇 초 동안 502 가 난다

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
    - [ ] 운영 DB 백업 → DNS 를 Lightsail 로 변경 → 크론 이전 → 소비자별 확인
    - [ ] Vercel b-hub 는 그대로 두었다가 안정된 뒤 중지(중지 전 사용자 확인). 문제가 생기면 DNS 를 되돌린다. 스키마가 같으므로 DB 는 되돌릴 필요가 없다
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
