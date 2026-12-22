# b-hub Rust 포팅 계획

기준 원본: `/Users/hyunseokbyun/development/b-hub` `dev` 브랜치 `bd027b5` (운영 배포 2026-12-18). 작성: 2026-12-22. 상태: 계획 수립, 구현 시작 전.

## 목표와 완료 기준

`api.gumyo.net` 뒤의 Bun 서버를 Rust 로 바꿔도 소비자(mail, Calendar, Storage, bblog, RESUME, Rirekisyo, weather, ESP32, dashboard, Banga)가 차이를 느끼지 못해야 한다.

- 같은 DB 상태에서 같은 요청을 원본과 Rust 에 보냈을 때 상태 코드, 헤더, 본문, DB 변경 결과가 같다.
- 요청마다 달라지는 값(시각, 난수 토큰)만 비교에서 정규화한다.
- 원본의 버그도 응답에 드러나면 그대로 옮기고 목록으로 남긴다. 고치는 일은 전환이 끝난 뒤 따로 한다.
- 기존 로그인 세션과 암호화된 메일·AI 자격증명이 전환 뒤에도 유효하다.

## 범위

| 구분 | 규모 |
| --- | --- |
| 메인 앱 TypeScript | 약 40,000줄 (화면 `page/` 10,991줄 포함) |
| API 라우트 등록 | 197개, CalDAV 24개 (원본 `docs/reference/api-endpoints.md` 집계) |
| MySQL 테이블 | 53개, MongoDB 컬렉션 2개 |
| 크론 | 4개 |

범위 밖: `deploy/upload-server`, `deploy/caldav-proxy` (별도 Docker 서비스이고 hub 와 HTTP 로만 통신), `scripts/` 일회성 작업, DB 스키마 변경.

## 원본에서 실측한 동작 (Rust 기본값과 다른 것)

원본 미들웨어와 `route/blog/category.ts` 를 로컬에서 `NODE_ENV=production` 으로 실행해 확인했다.

- 입력 검증이 가드보다 먼저다. 세션 없이 잘못된 본문을 보내면 401 이 아니라 400 이다. 단 `weather`, `metrics` 수집, `logs` 수집은 키 가드가 먼저다. 라우트마다 원본 순서를 그대로 옮긴다.
- 오류 본문이 세 종류다.
    - 앱 오류: `{"success":false,"error":{"code","message"}}`
    - 검증 실패: `{"data":<입력>,"error":[<zod issue>],"success":false}`
    - 평문: `Malformed JSON in request body` (400, content-type 없음), `404 Not Found`, `Internal Server Error`
- 허용되지 않은 메서드는 405 가 아니라 404 평문이다. 끝에 `/` 가 붙은 경로도 404 다.
- CORS 거부는 오류가 아니다. `Access-Control-Allow-Origin` 만 빠진 정상 응답이고, preflight 는 항상 204 다.
- `/api/auth/get-session` 은 봉투 없이 원시 응답이며 세션이 없으면 200 `null` 이다.

## 결정

| 항목 | 상태 | 내용 |
| --- | --- | --- |
| 구현 주체 | 전제 | 이번에는 Claude 가 구현한다. 2026-09 `b-hub-rust` 의 "사용자가 직접 학습하며 구현" 합의(ADR-001)와 다르다 |
| 인증 | 사용자 결정 | better-auth 소스를 분석해 전용 Rust crate 로 구현한다 |
| 배포 위치 | 사용자 결정 (2026-12-22) | MySQL 이 있는 Lightsail(서울)에 컨테이너로 함께 둔다. RAM 이 모자라면 사용자가 인스턴스를 올린다 |
| 전환 방식 | 사용자 결정 (2026-12-22) | `api.hyns.dev` 에서 전체를 시험한 뒤 `api.gumyo.net` 을 Lightsail 로 한 번에 옮긴다. 경로별 Vercel rewrite 는 쓰지 않는다 |
| 코드 위치 | 제안 | 이 폴더(`hub`)를 새 저장소로 쓴다 |
| 이미지 렌더링 | 7단계에서 결정 | 아래 위험 참조 |

### 스택 (2026-12-22 crates.io 확인 버전)

`axum` 0.8.9, `tokio` 1.55, `sqlx` 0.9.1, `mongodb` 3.11, `redis` 1.8.5, `aws-sdk-s3` 1.166, `reqwest` 0.13.5, `lettre` 0.11.26, `async-imap` 0.12, `mail-parser` 1.0.6, `rrule` 0.14, `quick-xml` 0.43, `maud` 0.28, `resvg` 0.51, `sentry` 0.49.6. ORM 대신 `sqlx` 를 쓰는 이유는 Drizzle 이 만드는 SQL 을 그대로 옮겨 정렬과 NULL 처리를 맞추기 위해서다.

### 배포 구성 (Lightsail)

근거: 서버 점검 기록(비공개), 운영 응답 실측(2026-12-22).

- 서버의 사양과 구성은 공개 저장소에 적지 않는다.
- Rust 서버는 `~/server/compose.yml` 에 컨테이너 하나로 추가하고 `mysql:3306` 에 내부 네트워크로 접속한다.- 이미지는 서버에서 빌드하지 않는다. 밖에서 `linux/amd64` 로 빌드해 올린다.
- 메모리 실측: 원본은 운영에서 평균 344MB(최대 372MB). Rust 뼈대 시험 서버는 20~28MB, 완성본 추정 30~100MB.
- MongoDB 는 Atlas 에 그대로 둔다.

Vercel 이 대신 해 주던 일이라 nginx 나 앱에서 맞춰야 하는 것:

- 앱이 지정하지 않은 응답에 붙는 `Cache-Control: public, max-age=0, must-revalidate`
- 응답 압축(현재 br), HTTP/2, 배지 이미지의 CDN 캐시(`CDN-Cache-Control`)
- 신뢰할 수 있는 `x-forwarded-for` (IP 레이트 리밋이 첫 값을 쓴다). nginx 가 외부에서 온 값을 덮어써야 한다
- `api.gumyo.net` TLS 인증서. 현재 서버 인증서는 `*.hyns.dev` 만 포함하므로 시험에는 충분하고, 전환 전에 `api.gumyo.net` 용을 DNS 검증 방식으로 미리 발급한다
- 크론 4개. 원본 인수 문서에는 비활성으로 적혀 있어 실제 상태를 먼저 확인한다
- 무중단 배포와 되돌리기. nginx 가 upstream IP 를 설정 읽을 때만 조회하므로 컨테이너 교체 뒤 reload 가 필요하다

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

## better-auth crate

이름은 가칭 `better-auth-port`, 워크스페이스 내부 crate. better-auth 1.7.25 는 MIT 라이선스라 이식할 수 있고, 저작권 고지를 crate 에 포함한다.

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
    - [ ] 빈 Rust 서버를 `api.hyns.dev` 에 올려 nginx → 컨테이너 경로 실증: 쿠키, 클라이언트 IP, SSE 스트리밍, 응답 헤더 (미검증)
    - [ ] 운영 DB 백업. 복사본 DB 를 만들 때와 전환 직전에 새로 만든다
    - [ ] 로컬 MySQL·MongoDB·Redis 와 합성 데이터. 운영 데이터는 쓰지 않는다
    - [ ] 같은 요청을 원본과 Rust 에 보내 상태·헤더·본문·DB 변경을 비교하는 도구. 외부 API(KMA, Gmail, Spotify, AI, IMAP/SMTP)는 녹화 응답 서버로 대체
    - [ ] `b-hub-rust` 의 기능 문서 123개를 현재 원본과 대조. 작성 뒤 커밋 35개(블로그 재디자인, 메일 수정)가 빠져 있다
- [ ] 1. DB 와 설정: 환경변수 검증, MySQL·Mongo·Redis 연결, 53개 테이블 타입, 날짜·숫자·NULL 의 JSON 표현, 자격증명 복호화(AES-256-GCM + scrypt, v1·v2)
- [ ] 2. 공통 미들웨어: CORS → 보안 헤더 → 로그 캡처 → 오류 처리, 404 규칙, Sentry
- [ ] 3. 인증·검증·가드: better-auth crate, zod 오류 JSON 재현, 가드(세션, 관리자, weather·device·metrics·spotify 키, 위젯·구독 토큰, 업로드 토큰, 크론 시크릿), 레이트 리밋

### API

- [ ] 4. health, logs, metrics, weather, resume, API 토큰
- [ ] 5. blog, drive, spotify, calendar(ICS·CalDAV)
- [ ] 6. ai(SSE 스트리밍), mail(Gmail·IMAP·SMTP)

### 마무리

- [ ] 7. 이미지: `/api/badge/image`, `/api/blog/posts/:id/thumbnail`, 드라이브 썸네일
- [ ] 8. 화면: 홈, 정책, `/admin`, `/manage`
- [ ] 9. 전환
    - [ ] `api.gumyo.net` 인증서 발급, 쿠키 도메인·OAuth·DB 를 운영 값으로 교체, 비교 도구 전체 재실행
    - [ ] 운영 DB 백업 → DNS 를 Lightsail 로 변경 → 크론 이전 → 소비자별 확인
    - [ ] Vercel b-hub 는 그대로 두었다가 안정된 뒤 중지(중지 전 사용자 확인). 문제가 생기면 DNS 를 되돌린다. 스키마가 같으므로 DB 는 되돌릴 필요가 없다
    - [ ] 다른 외부 앱이 쓰지 않으면 DB 접속 경로 정리

## 위험

| 위험 | 대응 |
| --- | --- |
| PNG·WebP 는 바이트 단위로 같게 만든다고 보장할 수 없다. 원본이 JS 라이브러리 `satori` 와 `sharp` 로 만든다 | Rust 로 옮기고 픽셀 차이 기준으로 비교. 눈에 띄는 차이가 남으면 두 경로만 Bun 유지 여부를 사용자에게 묻는다 |
| zod 오류 문구·순서가 검증 실패 응답에 그대로 나간다 (검증 지점 125곳) | 스키마별 실패 입력을 만들어 원본 출력과 비교 |
| 메일 파싱·IMAP 라이브러리 차이 | 합성 메일 원문 모음으로 `mailparser` 결과와 비교. 실제 발송은 사용자 승인 뒤 본인 계정으로만 |
| 문자열 길이 계산이 다르다 (JS 는 UTF-16, Rust 는 바이트) | 길이 제한과 자르기를 UTF-16 기준 공용 함수로 통일 |
| 한 번에 전환하므로 놓친 차이가 모든 소비자에게 동시에 나타난다 | 9단계 전에 소비자 10개의 계약 목록(`consumer-contracts.md`)을 전부 비교 도구로 통과시키고, DNS 유효 시간을 짧게 둔다 |
| 전환 중 원본이 계속 바뀐다 | 원본 변경 시 해당 경로의 비교를 다시 돌려 차이를 확인 |
