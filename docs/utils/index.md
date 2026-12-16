# utils/ — 보조 스크립트·툴 기록

> 작업에 사용한 일회성/운영 스크립트를 기록한다. (`~/.claude/convention/ai-process.md` §9)

## 레포 내 스크립트 (`scripts/`)

| 스크립트 | 용도 | 실행 |
|----------|------|------|
| `scripts/backfill-thread-id.ts` | IMAP 메일의 `thread_id` 백필 — 계정별 전체 메시지를 스캔해 `computeThreadIds`(`lib/mail-thread.ts`)로 References 기반 threadId 를 계산, `thread_id` 가 NULL 인 행만 갱신 | `bun run scripts/backfill-thread-id.ts` (`--dry-run` 지원) |
| `scripts/backfill-post-published-at.ts` | 발행 글의 `published_at` 백필 — `isPublished = 1 AND published_at IS NULL` 인 행에 `published_at = created_at` 을 채운다(멱등, 대상 0건이면 UPDATE 생략). 옛 코드는 새 글을 발행해도 `published_at` 을 채우지 않으므로 **새 코드를 운영에 올리기 직전에 다시 실행**한다 | `bun run scripts/backfill-post-published-at.ts` (`--dry-run` 지원, 운영은 `bun --env-file=.env.production.local run scripts/backfill-post-published-at.ts`) |
| `scripts/seed-site-tools.ts` | `site_tools` 기본 7행(storage · mail · deal · calendar · luck · badge · rirekisyo, `sort_order` 10 ~ 70) 시드 — 이미 있는 slug 는 건드리지 않고 없는 것만 insert(멱등) | `bun run scripts/seed-site-tools.ts` (`--dry-run` 지원) |
| `scripts/widen-post-description.ts` | `posts.description` text → longtext 직접 변경 — `--backup-file <경로>` 로 전체 행을 JSON 으로 백업(이미 있는 파일은 덮어쓰지 않음)한 뒤 `ALTER TABLE posts MODIFY description longtext NOT NULL` 실행, 컬럼 타입 · 글 수 · 본문 문자/바이트 합 · 행별 SHA-256 을 변경 전과 대조(불일치면 종료 코드 1). 이미 longtext 면 아무것도 안 함(멱등). `db:push` 가 이 변경을 `truncate` 로 처리하려 해서 만든 스크립트([bug](../bug/2026-12-16-drizzle-push-text-to-longtext-truncate.md)) | `bun run scripts/widen-post-description.ts --dry-run`, 실제 실행은 `--backup-file drizzle/backup-posts-<날짜>.json` (백업 파일은 gitignore 대상 `drizzle/` 아래). 2026-12-16 프로덕션 실행 완료 |

배경: [bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md) · 블로그 재디자인 스크립트 3종은 [domains/blog.md](../domains/blog.md) "운영 반영 절차" · [bug/2026-12-16-drizzle-push-text-to-longtext-truncate.md](../bug/2026-12-16-drizzle-push-text-to-longtext-truncate.md)

## 문서 폴더 내 진단 스크립트 (`docs/utils/`, 읽기 전용)

프로덕션 DB 를 대상으로 할 때는 `DATABASE_URL` 한 줄을 담은 `.env.production.local`(gitignore `.env.*.local`)을 만들어 `bun --env-file=.env.production.local run <스크립트>` 로 실행한다. 조정자(AI)는 그 파일을 읽지 않고 명령에만 넘긴다. 작업 후 파일은 삭제한다.

| 스크립트 | 용도 | 실행 |
|----------|------|------|
| `docs/utils/check-audit-duplicates.ts` | unique 추가 전 중복 행 검사 — `mail_messages`(account_id, folder_id, remote_message_id) 그룹, `calendar_subscription` user_id 그룹 | `bun --env-file=.env.production.local run docs/utils/check-audit-duplicates.ts` |
| `docs/utils/check-audit-indexes.ts` | 감사 대상 11개 테이블의 실제 인덱스(이름·unique 여부·컬럼) 조회 — push 부분 적용 진단용 | `bun --env-file=.env.production.local run docs/utils/check-audit-indexes.ts` |
| `docs/utils/check-audit-recent-errors.ts` | 최근 6시간 `log_events`·최신 `mail_sync_logs`(error_message 포함)·`mail_accounts` 동기화 상태·최신 `weather_api_log` 조회 — 배포 후 장애 진단용 | `bun --env-file=.env.production.local run docs/utils/check-audit-recent-errors.ts` |
| `docs/utils/check-blog-read-paths.ts` | 블로그 읽기 경로를 운영 MySQL 에서 실제로 돌려 응답 모양 · 공개 판정을 확인(SELECT 만, 세션 READ ONLY, 쓰기 메서드 차단). 2026-12-16 실행: 33 통과, `explain` 1건은 스크립트의 EXPLAIN 결과 읽기 결함으로 실패(조회 문제 아님). 고침(같은 날): mysql2 `pool.query` 의 실제 반환 `[rows, fields]` 를 그대로 받아 `readExplainRows` 가 읽는다(객체 행 · `rowsAsArray` 배열 행 모두, 열 이름은 `fields`). 서버 기본 형식이 TREE · JSON(`EXPLAIN` 한 열)이면 `EXPLAIN FORMAT=TRADITIONAL` 로 다시 실행하고, 그래도 표로 읽지 못하면 절 전체를 실패시키지 않고 항목별 `warn` 에 받은 열 이름을 남긴다. 태그 목록은 공개 범위(`publicOnly: true`)로 확인해 `postCount` 0 인 태그가 있으면 fail | `bun --env-file=.env.production.local run docs/utils/check-blog-read-paths.ts [--post-id N] [--user-id ID] [--keyword W]` |
| `docs/utils/check-blog-write-paths.ts` | 글 쓰기 경로(초안 저장 · 충돌 409 · 동시 저장 · 예약 · 예약 취소 · 발행 · 작업본 · 토글 · 삭제)를 실제 MySQL 에서 확인. 숨김 글 1편을 만들고 지우며, SQL 실행 직전에 시험 글이 아닌 행의 쓰기를 막고, 끝에 기존 글 · 태그 연결 · 작업본 · 댓글의 해시가 시험 전과 같은지 비교한다. 2026-12-17 운영 DB 실행: 19 통과 0 실패, 글 28편 그대로 | `bun --env-file=.env.production.local run docs/utils/check-blog-write-paths.ts --write-one-hidden-post` |

배경: [bug/2026-09-07-mail-sync-account-remote-index.md](../bug/2026-09-07-mail-sync-account-remote-index.md), [quality-assurance/2026-09-07-audit-deploy-verification.md](../quality-assurance/2026-09-07-audit-deploy-verification.md)

## 규칙

- 새 스크립트는 `scripts/` 에 두고 이 표에 1행 추가한다(용도·실행법·`--dry-run` 지원 여부).
- 실 DB 를 변경하는 스크립트는 반드시 dry-run 모드를 먼저 제공·실행한다.
