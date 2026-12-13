# utils/ — 보조 스크립트·툴 기록

> 작업에 사용한 일회성/운영 스크립트를 기록한다. (`~/.claude/convention/ai-process.md` §9)

## 레포 내 스크립트 (`scripts/`)

| 스크립트 | 용도 | 실행 |
|----------|------|------|
| `scripts/backfill-thread-id.ts` | IMAP 메일의 `thread_id` 백필 — 계정별 전체 메시지를 스캔해 `computeThreadIds`(`lib/mail-thread.ts`)로 References 기반 threadId 를 계산, `thread_id` 가 NULL 인 행만 갱신 | `bun run scripts/backfill-thread-id.ts` (`--dry-run` 지원) |

배경: [bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md)

## 문서 폴더 내 진단 스크립트 (`docs/utils/`, 읽기 전용)

프로덕션 DB 를 대상으로 할 때는 `DATABASE_URL` 한 줄을 담은 `.env.production.local`(gitignore `.env.*.local`)을 만들어 `bun --env-file=.env.production.local run <스크립트>` 로 실행한다. 조정자(AI)는 그 파일을 읽지 않고 명령에만 넘긴다. 작업 후 파일은 삭제한다.

| 스크립트 | 용도 | 실행 |
|----------|------|------|
| `docs/utils/check-audit-duplicates.ts` | unique 추가 전 중복 행 검사 — `mail_messages`(account_id, folder_id, remote_message_id) 그룹, `calendar_subscription` user_id 그룹 | `bun --env-file=.env.production.local run docs/utils/check-audit-duplicates.ts` |
| `docs/utils/check-audit-indexes.ts` | 감사 대상 11개 테이블의 실제 인덱스(이름·unique 여부·컬럼) 조회 — push 부분 적용 진단용 | `bun --env-file=.env.production.local run docs/utils/check-audit-indexes.ts` |
| `docs/utils/check-audit-recent-errors.ts` | 최근 6시간 `log_events`·최신 `mail_sync_logs`(error_message 포함)·`mail_accounts` 동기화 상태·최신 `weather_api_log` 조회 — 배포 후 장애 진단용 | `bun --env-file=.env.production.local run docs/utils/check-audit-recent-errors.ts` |

배경: [bug/2026-09-07-mail-sync-account-remote-index.md](../bug/2026-09-07-mail-sync-account-remote-index.md), [quality-assurance/2026-09-07-audit-deploy-verification.md](../quality-assurance/2026-09-07-audit-deploy-verification.md)

## 규칙

- 새 스크립트는 `scripts/` 에 두고 이 표에 1행 추가한다(용도·실행법·`--dry-run` 지원 여부).
- 실 DB 를 변경하는 스크립트는 반드시 dry-run 모드를 먼저 제공·실행한다.
