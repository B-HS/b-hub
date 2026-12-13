# mail 계정 순서 저장 · 메일 도메인 점검 수정 (2026-12-13)

> 브랜치 `feat/mail-account-order` → `dev` 병합 · 프로덕션 배포 완료(2026-12-13). 합의: [../acknowledge/2026-12-13-mail-account-order.md](../acknowledge/2026-12-13-mail-account-order.md). 프런트(mail 레포)의 재디자인과 한 작업으로 진행했다.

## 무엇을 했나

| 구분 | 내용 | 커밋 |
| --- | --- | --- |
| 계정 순서 저장 | `mail_accounts.sort_order` 컬럼, `PUT /api/mail/accounts/order`, 목록 정렬 `sort_order asc, id asc`, 새 계정은 맨 뒤 | `b586bf3` |
| 점검 결함 수정 | 동기화 · 프로바이더 · 계정 8항목(BE-2), 메시지 · 발송 · 첨부 11항목(BE-3), 후속 보완 5건 | `04e80fe` |
| 문서 | 도메인 · 계약 · 스키마 반영 이력 · 버그 기록 2건 · 수정 결과와 배포 뒤 확인 체크리스트 | `a46bd71`, `a8c5f14`, `d600e80` |
| 이전 세션 문서 | 2026-09-07 세션이 남긴 미커밋 문서 8건을 별도 커밋으로 분리 | `1a7d227` |

## 진행 방식

1. 점검: Workflow 로 영역별 탐색(백엔드 2 · 계약 1 · 프런트 5) → 반박 검증 4묶음. 80건 중 78건 확정, 백엔드 20건.
2. 수정: BE-1(계정 순서) → 독립 리뷰 → BE-2 → BE-3 순차 → 독립 리뷰 2개(blocker · major 0건) → 후속 보완.
3. 검증: `bunx tsc --noEmit` 오류 0, `bun test` 3577 통과 0 실패(시작 전 3437). 실제 Gmail · IMAP 서버로는 확인하지 못했다.
4. 배포: 프로덕션 `db:push`(사용자 실행) → `dev` fast-forward 푸시 → Vercel 반영 확인(`PUT /api/mail/accounts/order` 무인증 응답 404 → 401).

## 계약에서 달라진 것

기존 요청 · 응답 모양은 그대로다. 추가된 것: `PUT /api/mail/accounts/order`, 상세 조회 `markRead=false`, 첨부 응답의 `contentId`, 계정 수정의 `displayName: null`, 임시보관 수정의 `accountId`. 뜻이 달라진 것: 전달의 `bodyHtml` 은 "본문 전체 대체" 가 아니라 "원문 위에 붙는 내 글" 이고 서버가 원문과 원문 첨부를 붙인다. 상세: [../reference/consumer-contracts.md](../reference/consumer-contracts.md), 프런트 쪽 계약 정본은 mail 레포의 `docs/quality-assurance/2026-12-13-audit/fix-plan.md` 1절.

## 남은 것

- 사용자 결정이 필요한 미룬 항목 4건과 배포 뒤 실제 서버 확인 체크리스트: [../quality-assurance/2026-12-13-mail-audit/fix-result.md](../quality-assurance/2026-12-13-mail-audit/fix-result.md)
- 항목별 증상 · 원인 · 해결: [../bug/2026-12-13-mail-audit-sync-fixes.md](../bug/2026-12-13-mail-audit-sync-fixes.md), [../bug/2026-12-13-mail-audit-message-fixes.md](../bug/2026-12-13-mail-audit-message-fixes.md)
