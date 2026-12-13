# HANDOFF — 2026-09-07 세션 스냅샷

> 최종 갱신: 2026-09-07 (KST 밤). 대응 코드: `dev` @ `4f97bd6` + 이 문서를 포함한 docs 갱신(미커밋 상태로 남길 수 있음 — 새 세션 첫 작업에서 `git status` 확인). 이 문서는 새 세션의 **단일 진입점**이며 매 핸드오프마다 덮어쓴다.
>
> 복기 신뢰도: 이 세션은 컨텍스트 압축을 두 번 거쳤다. 전수 감사·1차·2차 배치의 대화 세부(누가 무엇을 언제 말했는지)는 압축 요약과 docs 로만 복원됐고, 그 부분의 정본은 [history/2026-09-06-audit-batch1.md](./history/2026-09-06-audit-batch1.md)·[history/2026-09-07-audit-batch2.md](./history/2026-09-07-audit-batch2.md)·[acknowledge/2026-09-06-consumer-repos-and-compat.md](./acknowledge/2026-09-06-consumer-repos-and-compat.md) 다. 3차 후반부터 배포·장애 대응까지는 직접 복기했다.

## 1. 프로젝트 한 줄 정의

b-hub(hyun-hub): Bun + Hono 단일 백엔드. 도메인 blog·mail·calendar(CalDAV)·drive·spotify·weather·resume·badge·logs·ai·metrics + SSR 어드민(`/admin`)·셀프서비스(`/manage`). MySQL(Drizzle, `db:push` 운영, 마이그레이션 파일 없음) + MongoDB(metrics). Vercel 단일 함수(`api/hub.js`) + 사용자 서버(`~/server`)의 Docker 2종(upload-server 4100, caldav-proxy 4000). 런타임 소비자 11개 레포(`~/development/` 에 클론, 지도는 acknowledge 문서).

## 2. 현재 목표

- **최종 목표**: 2026-09-06 전수 감사에서 나온 약 150건(D 데이터 손실·S 보안·E 즉시 오류·R 서버리스·P 성능)을 **요청/응답 계약 불변 + 소비자 동작 100% 보장** 전제로 수정하고 프로덕션에 안정 배포한다.
- **현재 마일스톤**: 1~4차 배치 전부 프로덕션 배포 완료(2026-09-07), 스키마 반영 완료, Docker 2종 재배포 완료, 배포 후 장애(Gmail 동기화) 근본 수정 완료. 남은 것은 운영 관측과 보류 결정들.
- **직전 작업**: Gmail 동기화 실패 원인 확정 → `idx_mail_messages_account_remote` 복원(`fe0fab8`) → 사용자가 db:push → "mail 해결" 확인 → 장애 기록·문서 커밋(`4f97bd6`) → 이 핸드오프 작성.

## 3. 완료 / 진행 중 / 미착수

### 완료 (전부 `dev` 에 병합·푸시·배포됨)

| 항목 | 커밋/브랜치 | 기록 |
|------|------|------|
| 전수 감사·소비자 계약 인벤토리·수정 계획 | — | [quality-assurance/2026-09-06-audit-findings.md](./quality-assurance/2026-09-06-audit-findings.md), [reference/consumer-contracts.md](./reference/consumer-contracts.md) |
| 1차(D·S·C-15) | `fix/audit-batch1-data-loss-security` | [history/2026-09-06-audit-batch1.md](./history/2026-09-06-audit-batch1.md) |
| 2차(E + 승인 A-1~A-5) | `fix/audit-batch2-immediate-errors` | [history/2026-09-07-audit-batch2.md](./history/2026-09-07-audit-batch2.md) |
| 3차(R + S-16·S-17 + E-09) | `fix/audit-batch3-serverless` (13 커밋 + docs) | [history/2026-09-07-audit-batch3.md](./history/2026-09-07-audit-batch3.md) |
| 4차(P, 응답 불변 범위) | `fix/audit-batch4-performance` (12 커밋 + docs, 중복 인덱스 FK 유지 `92d5a40`) | [history/2026-09-07-audit-batch4.md](./history/2026-09-07-audit-batch4.md) |
| 통합 패치로그(도메인별 전수) | `b9f744d` | [history/2026-09-07-audit-patch-log.md](./history/2026-09-07-audit-patch-log.md) |
| 프로덕션 db:push(unique 2 + 인덱스 8 추가·3 제거 + 배포 후 인덱스 1) | 사용자 터미널 실행 | [quality-assurance/2026-09-07-audit-deploy-verification.md](./quality-assurance/2026-09-07-audit-deploy-verification.md) §1 |
| dev 병합·Vercel 배포·무인증 스모크 | `d226fc7` 이후 자동 배포 | 같은 문서 §2 |
| Docker 재배포(upload-server, caldav-proxy) | 사용자 서버 | 같은 문서 §1, [deploy.md](./deploy.md) §4 |
| 소비자 확인 | 사용자: bblog·RESUME·mail·Calendar·Storage 정상 | 같은 문서 §3 |
| 배포 후 장애: Gmail 동기화 실패 | `04a8ce3` `48268a8` `fe0fab8` + docs `4f97bd6` | [bug/2026-09-07-mail-sync-account-remote-index.md](./bug/2026-09-07-mail-sync-account-remote-index.md) |
| Claude Code 권한 프롬프트 폭주 원인 확정·수정 | `~/.claude/settings.json` `blockReadsOutsideWorkingDirectories: false`(백업 `settings.json.bak-20260907`) | 메모리 `permission-allowlist-for-agents` |

### 진행 중

- 없음(코드). 이 HANDOFF 와 함께 손본 docs(`reference/db-schema.md`·`deploy.md`·`quality-assurance/2026-09-06-audit-findings.md`·`acknowledge/2026-09-06-consumer-repos-and-compat.md`·`index.md`·`bug/index.md`·`utils/index.md`)는 **사용자 요청 시** 커밋한다. 다음 한 줄: `git status --short` 로 미커밋 docs 를 확인하고, 사용자가 "문서 커밋" 이라 하면 `docs/` 브랜치 → dev fast-forward → push.

### 미착수 · 보류 (사용자 결정 또는 사용자 작업)

| 항목 | 상태 | 관련 |
|------|------|------|
| weather `WEATHER_KMA_API_ERROR (HTTP 401)` | **사용자가 "신경 끄라" 고 보류**. 실측: KMA 는 빈 `serviceKey` → 401, 잘못된 키 → 403. 코드 경로 불변 → Vercel `KMA_API_KEY` 값 문제로 추정 | `compose/weather.ts:9`, `service/domain/weather/kma-api.ts` |
| Vercel 크론 재활성화 | 사용자가 크론 비활성화 중. 켜려면 `CRON_SECRET` == `UPLOAD_SERVER_SECRET` 이거나 코드가 `CRON_SECRET` 을 읽도록 수정(A안, 미결정) | `lib/cron-auth.ts`, `route/drive/lifecycle.ts`, `route/metrics/archive.ts`, `route/logs/purge.ts`, `compose/drive.ts:289` |
| P-03 sharp/satori/resvg 지연 import | preview 배포로 badge·썸네일 렌더 검증 후 결정 | `compose/shared.ts:1-5` |
| P-10·P-11 IMAP/Gmail 프로토콜 호출 축소 | 사용자 결정 대기(1차 데이터 손실 수정 직후라 위험) | `service/domain/mail/providers/*` |
| A-6~A-10 | 보류·미적용(acknowledge "A-6~A-9 최종 결정") | — |
| Rirekisyo K-1/K-2 | 소비자 측 수정 대기 | `~/development/Rirekisyo` |
| GitHub Dependabot high 1건 | dev 푸시마다 알림. 미확인 | https://github.com/B-HS/b-hub/security/dependabot/2 |
| `.env.production.local` 삭제 | 사용자가 db:push 를 위해 재생성했음. 삭제 여부 미확인 | 저장소 루트(gitignore) |
| 소비자 확인 잔여 | weather 웹·ESP32, ESP32 로그·dashboard, Spotify 위젯, /manage 는 "추후" | 체크리스트 §3 |
| 24시간 관측 | `/admin/logs` 오류 급증 여부(크론 항목은 비활성이라 해당 없음) | 체크리스트 §4 |

## 4. 의사결정 요약

정본은 [acknowledge/2026-09-06-consumer-repos-and-compat.md](./acknowledge/2026-09-06-consumer-repos-and-compat.md)(절 제목으로 찾기). 핵심만:

- **계약 불변 원칙** — 성공 응답 바이트 동일, 상태 코드 변경은 사용자 개별 승인(A-1~A-5 적용, A-6~A-10 보류/미적용).
- **배치 브랜치 스택** — 직전 배치 브랜치에서 분기, 도메인별 Conventional Commit, 마지막에 dev fast-forward. 기각: 배치별 개별 배포(1차 unique 와 3차 코드가 서로 전제).
- **3차 착수 결정** — R-01 은 `@vercel/functions` `waitUntil` 을 들이지 않고 응답 전 await(단, Discord 알림만 fire-and-forget 유지). R-06 은 락 실패 시 409 가 아니라 0 결과 성공 응답. R-07/R-08/R-22/R-32 스트리밍은 보류.
- **3차 회귀 리뷰 원복 3건** — admin GET 로그아웃 signOut 복원, purge 크론 GET 전용, 대시보드·오버뷰 `use('*')` 가드 복원.
- **4차 착수 결정** — P 중 응답 바이트 불변 범위만(표 참조). 기각: description 제거·LIMIT·이미지 축소·now-playing 캐시·Redis INCR·timeRange·countDocuments 캐시·P-03·P-10/P-11.
- **4차 회귀 리뷰** — 미승인 1건은 반박, 보강 3건(`resetMongo(stale?)` 멱등화, comments·messages 타이브레이크, 중복 인덱스). **FK 컬럼 단일 인덱스 2종은 push 실측 후 유지**(drizzle 가 CREATE 전 DROP → `ER_DROP_INDEX_FK`).
- **배포 당일 결정** — 프로덕션 DB 접근은 `.env.production.local` + `--env-file`(값 미노출), db:push 는 사용자 TTY(unique 추가 시 대화형 truncate 질문), Gmail 장애는 unique 되돌리기(D-05 재발)나 직렬화(증상 완화) 대신 인덱스 복원, 원문 가시화 3단계, weather 보류, 브라우저 자동화 미사용.
- **작업 방식** — 병렬 작업(구현·회귀 리뷰·문서)은 Workflow + opus(사용자 지시 2026-09-07). 권한 프롬프트 원인은 `blockReadsOutsideWorkingDirectories`(전역 설정) 였고 false 로 변경.

## 5. 사용자 방향성 & 작업 규칙

- 답변은 **간결·존댓말·이모지 없음**. 진행률을 **퍼센트**로 물으면 표로 답한다. 결과부터, 근거는 짧게. 사용자가 화났을 때 변명 대신 원인·다음 행동만.
- **권한 프롬프트를 극도로 싫어한다.** 에이전트 프롬프트에 도구 규칙(Read/Grep/Glob 우선, Bash 는 `git diff HEAD -- <경로>`·`git show HEAD:<경로>`·`bun test <경로>`·`bunx prettier`·`bunx tsc --noEmit`·`git status --short` 형태만, `cd`·`sed`·`awk`·파이프·리다이렉트·임시 파일 금지)을 반드시 넣는다. 세션 시작 시 권한 모드가 auto 가 아닌지, 전역 `blockReadsOutsideWorkingDirectories` 가 false 인지 확인한다.
- **병렬·리서치·구현 배치는 Workflow + `model: 'opus'`**(검증 단계 `effort: 'high'`). 단일 Agent 호출 금지(마지막 예외였던 3차 문서 에이전트 이후 전부 Workflow).
- **기존 동작 100% 보장**이 최우선. 소비자 관측 가능한 차이는 승인 없이는 만들지 않는다. 회귀 리뷰는 소비자 그룹별 독립 리뷰어 + 미승인 항목 반박 검증.
- 커밋: Conventional Commits, type 영어 + 한국어 명사형, 도메인별 분리, **AI 트레일러(`Co-Authored-By`·`Claude-Session:`) 절대 금지**(하네스 안내보다 사용자 규칙 우선), `git add` 선별, force push 금지, 사용자 요청 전 커밋·푸시 금지(배치 흐름 안에서는 "커밋·푸시" 지시가 있었음 — 새 작업은 다시 확인).
- `.env` 계열 읽기·쓰기 금지. 프로덕션 DB 작업은 §7 절차. 시크릿은 채팅에 붙이지 않게 안내한다.
- 브라우저(Chrome) 자동화 제안은 거부됐다. 다시 제안하지 않는다.
- 코드 컨벤션: arrow only, 반환 타입 미명시, any/enum 금지, 코드 주석 금지(영어 JSDoc 만), 매직넘버 상수화, Drizzle 은 compose/ 안에서만, 에러 3파일 + `createAppError`, 응답 헬퍼, `throw new Error` 금지(테스트 포함 — 훅이 막음, `createAppError` 또는 `Promise.reject` 사용).
- 문서는 `docs/` 분류(memory·history·bug·acknowledge·feedback·quality-assurance·utils)에 저장하고 `PROCESS.md` 체크리스트를 스텝마다 갱신한다.

## 6. 미해결 질문 / 사용자 확인 필요

1. 크론을 다시 켤 것인가. 켠다면 A안(코드가 `CRON_SECRET` 읽기) / B안(`UPLOAD_SERVER_SECRET` 값을 `CRON_SECRET` 과 동일하게).
2. weather 401 — Vercel `KMA_API_KEY` 값을 확인할 것인가(빈 값·만료 의심).
3. P-03 preview 배포 검증을 진행할 것인가.
4. P-10·P-11 을 진행할 것인가.
5. Dependabot high 1건 처리 여부.
6. `.env.production.local` 을 삭제했는가.
7. 잔여 소비자 확인(weather/ESP32·dashboard·Spotify 위젯·/manage) 시점.

## 7. 환경 & 전제

- Bun 1.4.2, drizzle-orm 0.45.2 / drizzle-kit 0.31.10, MySQL 9(Docker `mysql:9`, 사용자 서버 `~/server`), MongoDB Atlas, Redis(`REDIS_URL` 설정됨 → mail·ai rate limit 공유 + weather 캐시), Sentry·Discord 는 사용자 결정으로 선택(값 존재 여부 불확실).
- Vercel: `origin/HEAD = dev`, **dev 푸시 = 프로덕션 자동 배포**(약 2~3분). 배포 반영 지표: `GET /api/logs/purge` 가 401(3차 신규 라우트), badge 응답의 `CDN-Cache-Control`(CDN 캐시 때문에 `?v=<ts>` 필요). Vercel CLI 미설치.
- 프로덕션 DB 작업: `.env.production.local` 에 `DATABASE_URL` 한 줄 → `bun --env-file=.env.production.local run <db:push | docs/utils/check-audit-*.ts>`. `bun x` 로 띄운 자식 프로세스에는 `--env-file` 이 전달되지 않는다(`bun run` 사용). drizzle-kit push: unique 추가 시 TTY 대화형 질문(첫 항목 "No" 선택), `--force` 로 우회 불가, DROP 을 CREATE 보다 먼저 실행, 프롬프트에서 오래 멈추면 DB 유휴 타임아웃으로 "connection is in closed state".
- 서버 Docker: upload-server 는 `cd ~/server/b-hub/deploy/upload-server && git pull && docker compose up -d --build`. caldav-proxy 는 `~/server/compose.yml` 의 서비스(`build: ./caldav-proxy`, `gumyo` 네트워크) → `~/server/caldav-proxy/` 사본에 `proxy.ts`·`Dockerfile` 을 복사한 뒤 `~/server` 에서 `docker compose up -d --build caldav-proxy`. `deploy/caldav-proxy` 에서 직접 `up` 하면 포트 4000 충돌.
- Vercel env: 코드가 읽는 항목 전부 존재(`KMA_API_KEY` 값의 유효성은 미확인). `GDRIVE_SERVICE_ACCOUNT_KEY`·`GDRIVE_OWNER_EMAIL` 은 미사용. 크론 4개는 비활성.
- 테스트: `bun test` 3437 pass / 253 파일, `bunx tsc --noEmit` 0. 검증 순서 typecheck → prettier → test.
- KMA API: `serviceKey` 빈 값 → HTTP 401, 잘못된 키 → 403(JSON `OpenAPI_ServiceResponse.cmmMsgHeader`).
- 소비자 레포는 `~/development/<name>`(bblog·RESUME·mail·Calendar·Storage·Rirekisyo·weather·ESP32 2종·dashboard·Banga·nextjs-portfolio·hn-alert). hn-alert 는 `/api/hn` 삭제로 전면 고장(방치 결정).
- Claude Code: 프로젝트 `.claude/settings.json` allowlist(읽기 Bash·git 읽기·`bun test`·`bunx tsc/prettier`·`git -C * …`), `settings.local.json` 에 전체 `Bash` 허용, `defaultMode: acceptEdits`. 이전 워크플로 스크립트는 세션 디렉터리 `workflows/scripts/` 에 남아 있다(`b-hub-fix-batch3`·`batch4`·`batch4-contract-regression-review`·`batch4-docs`).

## 8. 다음 세션 TODO (우선순위 순)

1. **미커밋 docs 확인·커밋** — `git status --short` 후 사용자 확인을 받아 `docs/handoff-2026-09-07` 브랜치 → dev ff → push. 대상: 이 문서 + `reference/db-schema.md`·`deploy.md`·`quality-assurance/2026-09-06-audit-findings.md`·`acknowledge/2026-09-06-consumer-repos-and-compat.md`·`index.md`·`bug/index.md`·`utils/index.md`.
2. **weather 401 해소(사용자가 재개하면)** — Vercel `KMA_API_KEY` 값 확인·재설정 → `curl -sI 'https://api.gumyo.net/api/weather/current?…'` 는 키가 필요하므로 사용자 확인 또는 `/admin/logs` 에 `WEATHER_KMA_API_ERROR` 가 더 안 쌓이는지 확인. 코드 변경 불필요.
3. **크론 재활성화 A안(사용자 승인 시)** — `lib/env.ts` 에 `CRON_SECRET` optional 추가, `verifyCronAuth` 호출 3곳(`route/drive/lifecycle.ts`·`route/metrics/archive.ts`·`route/logs/purge.ts`)과 `compose/drive.ts:289` 의 시크릿 소스를 `env.CRON_SECRET ?? env.UPLOAD_SERVER_SECRET` 로, 테스트(`tests/route/drive/lifecycle.test.ts`·`tests/route/logs/purge.test.ts`) 갱신, `docs/reference/env.md`·`deploy.md` 반영. 완료 조건: Vercel Cron Jobs 로그 200.
4. **24시간 관측** — `/admin/logs` 에 `MAIL_PROVIDER_ERROR`·`INTERNAL_ERROR` 급증 없음. 있으면 이제 설명에 원문(cause 포함)이 있으니 그대로 진단.
5. **Dependabot high 1건** — 링크 확인 후 의존성 갱신(`bun update <pkg>`), 테스트, 별도 브랜치.
6. **P-03 preview 검증** — `compose/shared.ts` 의 sharp/satori/resvg 를 동적 import 로 바꾼 브랜치를 Vercel preview 에 올려 `/api/badge/image`·`/api/blog/posts/:id/thumbnail` PNG 확인 후 결정. preview 환경에는 `DATABASE_URL` 등 env 가 없어 부팅 실패하므로 Preview 스코프 env 추가가 선행.
7. **P-10·P-11** — 사용자 승인 후 Workflow + opus, 1차 identityScope·unique 규칙 유지 조건으로.
8. **Rirekisyo K-1/K-2** — 소비자 레포 수정(commuting 필드명, `web` 타입 무시).
9. **잔여 소비자 확인** — weather/ESP32(키 필요), dashboard ingest, Spotify 위젯, /manage 발급.

## 9. 문서 지도

| 문서 | 내용 |
|------|------|
| [index.md](./index.md) | docs 진입점·읽기 순서·문서 표 |
| [PROCESS.md](./PROCESS.md) | 진행 체크리스트(감사 후속 a~j + 배포 후 이슈 a~f, 전부 완료) |
| [architecture.md](./architecture.md) · [deploy.md](./deploy.md) · [testing.md](./testing.md) | 구조·배포(DB 반영 이력·Docker 경로)·테스트 |
| [domains/*.md](./domains/) | 도메인별 설계·엔드포인트·4차까지 반영 내역 |
| [reference/api-endpoints.md](./reference/api-endpoints.md) · [db-schema.md](./reference/db-schema.md) · [env.md](./reference/env.md) · [lib-utilities.md](./reference/lib-utilities.md) · [shared-services.md](./reference/shared-services.md) · [consumer-contracts.md](./reference/consumer-contracts.md) | 전수 레퍼런스(스키마 반영 이력 포함) |
| [quality-assurance/2026-09-06-audit-findings.md](./quality-assurance/2026-09-06-audit-findings.md) | 감사 발견 전수 + 배치별 처리 상태 |
| [quality-assurance/2026-09-07-audit-deploy-verification.md](./quality-assurance/2026-09-07-audit-deploy-verification.md) | 배포 전·후 체크리스트(진행 표시 포함) |
| [acknowledge/2026-09-06-consumer-repos-and-compat.md](./acknowledge/2026-09-06-consumer-repos-and-compat.md) | 레포 지도·모든 결정·회귀 리뷰 조치·배포 당일 결정 |
| [history/2026-09-07-audit-patch-log.md](./history/2026-09-07-audit-patch-log.md) · batch1~4 | 무엇을 왜 고쳤는지 도메인별·배치별 |
| [bug/2026-09-07-mail-sync-account-remote-index.md](./bug/2026-09-07-mail-sync-account-remote-index.md) | 배포 후 Gmail 동기화 장애 |
| [utils/index.md](./utils/index.md) | 진단 스크립트 3종 사용법 |
| [memory/stack-and-invariants.md](./memory/stack-and-invariants.md) | 절대 규칙 정본 |
| 세션 메모리(`~/.claude/projects/-Users-hyunseokbyun-development-b-hub/memory/`) | `permission-allowlist-for-agents`, `workflow-opus-for-parallel-work` |
