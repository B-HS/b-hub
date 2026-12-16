# bug/ — 버그 기록

> 버그 1건 = 1파일. 필수 항목: 대상 파일 / 증상 / 근본 원인 / 해결 / (있으면) 재발 방지·백필. (`~/.claude/convention/ai-process.md` §9)

## 목록

| 파일 | 요약 | 상태 |
|------|------|------|
| [2026-12-16-drizzle-push-text-to-longtext-truncate.md](./2026-12-16-drizzle-push-text-to-longtext-truncate.md) | `posts.description` text → longtext 를 `db:push` 하려 하자 drizzle-kit 이 `truncate table posts` 를 실행 목록에 넣음(적용 전 미리 보기에서 중단, 데이터 손실 없음). 백업 + 검증이 붙은 `scripts/widen-post-description.ts` 로 직접 변경. 타입을 바꾸는 push 는 `--verbose --strict` 로 문장을 먼저 본다 | 해결 (프로덕션 반영 완료) |
| [2026-12-13-mail-audit-message-fixes.md](./2026-12-13-mail-audit-message-fixes.md) | 메일 점검 BE-3 — 전달에서 원문 본문·첨부 누락(K-4), 첨부 isInline 오판으로 실제 첨부 숨김·`hasAttachments` 오염(K-3), Gmail 답장 스레드 미연결·`Re:`/`Fwd:` 누적(K-5), 이동·삭제 뒤 폴더 카운트 미갱신, 전체 읽음이 원격 뒤에 DB 갱신, 일괄 처리의 없는 id 하나로 전체 404, Gmail HTML 전용 메일 본문 검색 누락, 첨부 파일 이름 퍼센트 인코딩, 상세 조회 읽음 처리 끄기(K-2), 임시보관 계정 변경(K-7) | 해결 (작업 트리, 미커밋) |
| [2026-12-13-mail-audit-sync-fixes.md](./2026-12-13-mail-audit-sync-fixes.md) | 메일 점검 BE-2 — IMAP `'error'` 리스너 부재로 프로세스 종료, Gmail 라벨 제거가 계정 전체 삭제로 이어짐(폴더 범위 이동·삭제로 분리), 사라진·`\Noselect` 폴더로 매 동기화 실패, Gmail 읽음·별표 미반영, 메시지 조회 429·5xx 를 건너뛰고 커서 전진, 메일 OAuth 가 로그인 scope 덮어씀, /manage 연결 테스트 실패에도 성공 flash, `displayName` 을 지울 수 없음(K-6) | 해결 (작업 트리, 미커밋) |
| [2026-09-07-mail-sync-account-remote-index.md](./2026-09-07-mail-sync-account-remote-index.md) | 감사 수정 배포 직후 Gmail 동기화가 30초 취소·lock wait 로 실패 — 1차 unique 변경으로 (account_id, remote_message_id) 접근 경로 소실 + 실패 원문이 로그 기록 실패에 덮임. 인덱스 복원·오류 원문 기록으로 해소 | 해결 (커밋 `04a8ce3`·`48268a8`·`fe0fab8`, 프로덕션 db:push 완료) |
| [2026-07-09-vercel-hono-detection-crash.md](./2026-07-09-vercel-hono-detection-crash.md) | Vercel production `/` 크래시(`Requested module is not instantiated yet`) — 빌더 hono 자동 감지 + better-auth 1.6 exports 조건 불일치. `framework: null` + JS 셔임 `api/index.js` + 번들 `api/hub.js` 로 해소 | 해결 (커밋 `e26ab62`·`c005003`·`09e13e1`) |
| [mail-imap-thread-id.md](./mail-imap-thread-id.md) | IMAP 메일이 thread 로 안 묶임 — `thread_id` 미설정. References 헤더 기반 `deriveThreadId` 도입 + 백필 스크립트 | 해결 (커밋 `81d1573`) |
