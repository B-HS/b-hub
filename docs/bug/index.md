# bug/ — 버그 기록

> 버그 1건 = 1파일. 필수 항목: 대상 파일 / 증상 / 근본 원인 / 해결 / (있으면) 재발 방지·백필. (`~/.claude/convention/ai-process.md` §9)

## 목록

| 파일 | 요약 | 상태 |
|------|------|------|
| [2026-09-07-mail-sync-account-remote-index.md](./2026-09-07-mail-sync-account-remote-index.md) | 감사 수정 배포 직후 Gmail 동기화가 30초 취소·lock wait 로 실패 — 1차 unique 변경으로 (account_id, remote_message_id) 접근 경로 소실 + 실패 원문이 로그 기록 실패에 덮임. 인덱스 복원·오류 원문 기록으로 해소 | 해결 (커밋 `04a8ce3`·`48268a8`·`fe0fab8`, 프로덕션 db:push 완료) |
| [2026-07-09-vercel-hono-detection-crash.md](./2026-07-09-vercel-hono-detection-crash.md) | Vercel production `/` 크래시(`Requested module is not instantiated yet`) — 빌더 hono 자동 감지 + better-auth 1.6 exports 조건 불일치. `framework: null` + JS 셔임 `api/index.js` + 번들 `api/hub.js` 로 해소 | 해결 (커밋 `e26ab62`·`c005003`·`09e13e1`) |
| [mail-imap-thread-id.md](./mail-imap-thread-id.md) | IMAP 메일이 thread 로 안 묶임 — `thread_id` 미설정. References 헤더 기반 `deriveThreadId` 도입 + 백필 스크립트 | 해결 (커밋 `81d1573`) |
