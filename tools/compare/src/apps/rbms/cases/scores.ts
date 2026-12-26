import type { CompareCase, CompareSuite } from '../../../types'

const CHART = { md5: 'a'.repeat(32), sha256: 'b'.repeat(64), title: '첫 곡', artist: '작곡가', level: 12 }
const PLAYED_AT = Date.UTC(2026, 0, 10)

const createJudge = (pgreat: number, great: number) => ({
    ...{ pgreat, great, good: 0, bad: 0, poor: 0, miss: 0 },
    ...{ epg: pgreat, lpg: 0, egr: great, lgr: 0 },
    ...{ fast: 0, slow: 0, combobreak: 0, avgjudge: 1200 },
})

const createScore = (pgreat: number, playedAt = PLAYED_AT) => ({
    api_version: 1,
    chart: CHART,
    player: { id: 'owner' },
    mode: 'BEAT_7K',
    clear: 'Hard',
    ex_score: pgreat * 2 + (100 - pgreat),
    max_ex_score: 200,
    judge: createJudge(pgreat, 100 - pgreat),
    max_combo: 100,
    total_notes: 100,
    passnotes: 100,
    minbp: 0,
    gauge_value: 82.5,
    options: { gauge: 'Hard', random: 'Random', scratch_auto: false, lntype: 0, input_device: 'keyboard', assist: [], judge_rate: 100, hispeed: 3 },
    played_at: playedAt,
    client: 'compare',
    seed: 12345,
    judge_algorithm: 'Combo',
    rule: 'LR2',
})

const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })
const submit = (name: string, json: unknown, actor?: string): CompareCase<string> => ({
    name,
    request: { method: 'POST', path: '/api/scores', json, actor },
})

const readFolder = (body: string) => {
    const { data }: { data?: { id?: string; folder?: { id?: string } } } = JSON.parse(body)
    return data?.id ?? data?.folder?.id ?? ''
}

export const scoreSuite: CompareSuite<string> = {
    name: 'scores',
    cases: [
        submit('토큰 없는 기록', createScore(80)),
        submit('첫 기록', createScore(80), 'game'),
        submit('같은 기록', createScore(80), 'game'),
        submit('더 좋은 기록', createScore(90, PLAYED_AT + 60_000), 'game'),
        submit('남의 기록', { ...createScore(80), player: { id: 'admin' } }, 'game'),
        submit('맞지 않는 점수', { ...createScore(80), ex_score: 199 }, 'game'),
        submit('모르는 규격', { ...createScore(80), api_version: 2 }, 'game'),
        get('차트', `/api/charts/${CHART.sha256}`),
        get('순위', `/api/charts/${CHART.sha256}/ranking`),
        get('순위의 틀린 쪽', `/api/charts/${CHART.sha256}/ranking?limit=0`),
        get('최고 기록', `/api/charts/${CHART.sha256}/best?player=owner`),
        get('플레이어의 기록', '/api/players/owner/scores'),
        get('최근 활동', '/api/fe/activity/recent'),
        get('요약', '/api/fe/stats/summary'),
        get('대시보드', '/api/fe/me/dashboard/overview', 'owner'),
        {
            name: '폴더 만들기',
            request: { method: 'POST', path: '/api/fe/me/folders', json: { name: '연습' }, actor: 'owner' },
            save: ({ body }) => ({ folder: readFolder(body) }),
        },
        get('폴더 목록', '/api/fe/me/folders', 'owner'),
        { name: '폴더 지우기', request: ({ folder }) => ({ method: 'DELETE', path: `/api/fe/me/folders/${folder}`, actor: 'owner' }) },
        get('난이도표의 머리', '/tables/nothing/header.json'),
    ],
}
