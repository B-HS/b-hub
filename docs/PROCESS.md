# b-hub Rust 포팅 계획

기준 원본: `/Users/hyunseokbyun/development/b-hub` `dev` 브랜치 `bd027b5` (운영 배포 2026-12-18). 작성: 2026-12-22. 상태: 0~3단계 진행 중.

## 목표와 완료 기준

b-hub 의 엔드포인트와 동작을 Rust 다운 코드로 옮긴다. `api.gumyo.net` 뒤의 서버를 바꿔도 소비자(mail, Calendar, Storage, bblog, RESUME, Rirekisyo, weather, ESP32, dashboard, Banga)가 그대로 동작해야 한다.

- 원본은 응답 모양과 동작을 확인하는 참고 자료다. JS 특유의 표기(숫자 형식, 키 순서, zod 오류 배열)는 따라 하지 않는다. (사용자 결정 2026-12-22)
- 맞춰야 하는 계약: 상태 코드, JSON 필드와 값, 오류 봉투의 `code`·`message`, 의미 있는 헤더, DB 변경 결과. 기준은 원본 `docs/reference/consumer-contracts.md` 의 "전 소비자 공통 불변 조건" 이다.
- 일부러 다르게 만든 동작은 비교 항목에 `intended` 로 이유와 함께 적는다.
- 기존 로그인 세션과 암호화된 메일·AI 자격증명이 전환 뒤에도 유효하다.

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

표의 마지막 세 가지는 원본의 빌드 설정 문제다. `bun build` 가 빌드 시점의 `NODE_ENV` 를 코드에 박아 넣어 운영에서도 개발용 분기가 켜져 있다.

## 결정

| 항목 | 상태 | 내용 |
| --- | --- | --- |
| 구현 주체 | 전제 | 이번에는 Claude 가 구현한다. 2026-09 `b-hub-rust` 의 "사용자가 직접 학습하며 구현" 합의(ADR-001)와 다르다 |
| 인증 | 사용자 결정 | better-auth 소스를 분석해 전용 Rust crate 로 구현한다 |
| 배포 위치 | 사용자 결정 (2026-12-22) | MySQL 이 있는 Lightsail(서울)에 컨테이너로 함께 둔다. RAM 이 모자라면 사용자가 인스턴스를 올린다 |
| 전환 방식 | 사용자 결정 (2026-12-22) | `api.hyns.dev` 에서 전체를 시험한 뒤 `api.gumyo.net` 을 Lightsail 로 한 번에 옮긴다. 경로별 Vercel rewrite 는 쓰지 않는다 |
| 코드 위치 | 사용자 결정 (2026-12-22) | 이 폴더(`hub`)를 새 저장소로 쓴다. 원격 저장소는 아직 없다 |
| 이미지 렌더링 | 7단계에서 결정 | 아래 위험 참조 |

### 코드 구조

| 위치 | 역할 |
| --- | --- |
| `src/middleware` | CORS, 보안 헤더, 실패 요청 기록 |
| `src/extract` | 가드(`CurrentUser`, `AdminUser`)와 입력 검증(`ValidJson`). axum extractor 라서 핸들러 인자 순서가 곧 검사 순서다 |
| `src/routes` | 도메인별 핸들러와 SQL |
| `src/error.rs` | `AppError`. 변형 이름이 응답의 `error.code` 가 된다 |
| `crates/better-auth-port` | better-auth 호환 세션·쿠키 |
| `tools/compare` | 원본과 Rust 비교 도구 |

SQL 은 `sqlx::query!` 로 쓰고 컴파일할 때 `database/schema.sql` 로 만든 로컬 DB(`hub_schema`)와 대조한다. 그래서 빌드 전에 `docker compose up -d --wait` 가 필요하다. 배포 이미지 빌드에는 DB 없이 쓰는 오프라인 정보(`cargo sqlx prepare`)를 0단계 배포 작업에서 추가한다.

### 배포 구성 (Lightsail)

근거: 서버 점검 기록(비공개), 운영 응답 실측(2026-12-22).

- 서버의 사양과 구성은 공개 저장소에 적지 않는다.
- Rust 서버는 `~/server/compose.yml` 에 컨테이너 하나로 추가하고 `mysql:3306` 에 내부 네트워크로 접속한다.
- 이미지는 서버에서 빌드하지 않는다. 밖에서 `linux/amd64` 로 빌드해 올린다.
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
    - [x] 로컬 MySQL·MongoDB·Redis 와 합성 데이터. 운영 데이터는 쓰지 않는다
    - [x] 같은 요청을 원본과 Rust 에 보내 상태·헤더·본문·DB 변경을 비교하는 도구(`cd tools/compare && bun run compare`). 외부 HTTP 요청은 가짜 서버로 돌린다. 원본끼리 비교해 헛차이 0건 확인(`--self`)
    - [ ] `b-hub-rust` 의 기능 문서 123개를 현재 원본과 대조. 작성 뒤 커밋 35개(블로그 재디자인, 메일 수정)가 빠져 있다
- [ ] 1. DB 와 설정
    - [x] 환경변수 검증, MySQL 연결 풀, 컴파일 시점 SQL 검사
    - [ ] Mongo·Redis 연결, 자격증명 복호화(AES-256-GCM + scrypt, v1·v2). 쓰는 도메인을 옮길 때 추가
- [ ] 2. 공통 미들웨어
    - [x] CORS, 보안 헤더, 기본 캐시 헤더, 압축, 실패 요청 기록, 오류 봉투, 404·405 (비교 30건 차이 0건)
    - [ ] Sentry, Discord 알림
- [ ] 3. 인증·검증·가드
    - [x] 세션 확인·만료·연장, 관리자 가드, 본문 검증. 카테고리·태그 API 로 확인 (비교 38건 차이 0건)
    - [ ] better-auth 의 OAuth 로그인·로그아웃과 나머지 경로
    - [ ] weather·device·metrics·spotify 키, 위젯·구독·업로드 토큰, 크론 시크릿 가드, 레이트 리밋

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
| 검증 규칙이 원본보다 느슨하거나 엄격해질 수 있다 (검증 지점 125곳) | 라우트마다 경계값과 잘못된 입력을 비교 항목에 넣는다. 첫 비교에서 배열 본문을 받아들이는 문제를 이렇게 찾았다 |
| 메일 파싱·IMAP 라이브러리 차이 | 합성 메일 원문 모음으로 `mailparser` 결과와 비교. 실제 발송은 사용자 승인 뒤 본인 계정으로만 |
| 문자열 길이 상한의 의미가 다르다 (원본은 이모지를 2로 센다) | DB 컬럼 길이와 같은 글자 수 기준을 쓴다 |
| 한 번에 전환하므로 놓친 차이가 모든 소비자에게 동시에 나타난다 | 9단계 전에 소비자 10개의 계약 목록(`consumer-contracts.md`)을 전부 비교 도구로 통과시키고, DNS 유효 시간을 짧게 둔다 |
| 전환 중 원본이 계속 바뀐다 | 원본 변경 시 해당 경로의 비교를 다시 돌려 차이를 확인 |
