# iidx

작성: 2026-12-26. 단일 앱의 iidx-rank 서버를 옮긴 것이다. 지금은 표 전체와 곡 목록만 있다.

## 표

`20261227002000_iidx_create` 가 14개를 만든다. 계정은 `iidx_account` 이고 id 는 원본의 UUID 그대로다. 다른 표는 모두 이것을 가리키며 그 열의 이름은 `account_id`, `author_id`, `owner_id` 등이다. `iidx_account.user_id` 는 이은 hub 사용자이고 비어 있을 수 있다. hub 사용자를 지우면 DB 는 이 열만 비운다.

## 곡 목록

| 주소 | `data` |
| --- | --- |
| `GET /api/iidx/catalog` | `{ charts, source }`. 지금 표에 있는 곡만, 곡 id 순서로 준다 |
| `GET /api/iidx/catalog/state` | `{ generation }`. 목록이 바뀌면 달라지는 글자다. 화면을 그리는 서버가 목록을 저장할 때 열쇠로 쓴다 |

- 읽지 못하면 503 `CATALOG_UNAVAILABLE` 이다.
- 갱신하는 주소와 정기 작업은 아직 없다. `Iidx::sync_catalog_daily` 는 오늘(UTC) 받았으면 지금 상태를 주고, `Iidx::sync_catalog` 는 늘 받는다. 시도한 뒤 60초 동안은 `SyncError::Cooldown` 이다. 함께 부르면 한 번만 받는다.
- 표의 모양이 하나라도 다르면 전체를 버리고 앞의 목록을 남긴다. 빠진 곡은 지우지 않고 `is_active` 만 끈다. 기록이 그 곡을 가리킨다.
- 곡명은 255자, 버전은 64자까지다. 넘는 것이 하나라도 있으면 갱신이 실패하고 앞의 목록이 남는다. 원본에는 한도가 없다.
- 표 안에 `<template>` 이나 `<select>` 가 있으면 실패한다. 해석기마다 글자를 다르게 읽어 곡 id 가 원본과 달라질 수 있다. 원본은 받는다.
- 맞춤 키(`match_key`)는 유니코드 17 에서 더해진 기호와 결합 문자가 든 제목에서 원본과 다르다. `regex` 크레이트의 표가 그보다 오래됐다. 곡 id 는 관계없다.
- **곡 id 의 규칙(`src/iidx/chart_title.rs`)은 바꾸지 않는다.** 저장된 기록과 배포된 크롬 확장이 같은 규칙으로 id 를 만든다. JavaScript 의 공백은 Rust 의 것과 다르므로 `javascript::text` 를 쓴다.

## 원본과 견준 자료

`tools/compare/golden/iidx` 에 있다. `cargo test iidx` 가 읽는다.

| 파일 | 내용 |
| --- | --- |
| `catalog-{normal,hard,intro}.html` | 원본의 시험 자료. Google Sheets 가 준 세 장 |
| `catalog.json` | 세 장의 해석 결과 전체와, 표를 바꾸거나 작게 만든 경우의 결과와 오류 문구 |
| `catalog-title.json` | 666곡과 특수한 글자 18개의 곡 id 와 맞춤 키 |
| `chart-id.json`, `chart-match-key.json` | 규칙 하나씩을 보는 제목 |

원본을 Bun 으로 불러 뽑았다. 뽑는 함수와 입력은 `tools/compare/src/apps/iidx/golden*.ts` 에 있다. `tools/compare` 에서 `SITES_ORIGIN_DIR=<단일 앱> bun run golden iidx` 로 다시 만들고 `--check` 를 붙이면 같은지만 본다.
