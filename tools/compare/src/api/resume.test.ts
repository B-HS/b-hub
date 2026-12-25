import type { SQL } from 'bun'
import { describe, expect, test } from 'bun:test'
import { cv, japaneseResume, webResume } from '../cases/resume'
import { createCsrfToken } from '../page-requests'
import type { Actor } from '../session'
import type { ApiRequest } from './request'
import { useHub } from './server'

const SHOWN = '/api/resume/public/web'
const WEB = '/api/resume/web'
const ADMIN = '/api/resume/admin'
const NOT_FOUND = [404, 'RESUME_NOT_FOUND']
const CONFLICT = [409, 'RESUME_CONFLICT']
const PARALLEL = 8

type Failure = { error: { code: string; fields?: { path: string; reason: string; limit?: number }[] } }
type Saved = { success: true; updatedAt: string; revision: string }
type Shown = { webResume: unknown; updatedAt: string; revision: string }
type Item = {
    id: number
    userId: string
    userEmail?: string
    type: string
    title: string
    data?: unknown
    isPublic: boolean
    isShownOnSite?: boolean
    createdAt: string
    updatedAt: string
    revision?: string
}
type Page = { data: Item[]; pagination: { page: number; limit: number; total: number; totalPages: number } }

const revisionOf = (id: number, updatedAt: string) => `${id}.${Date.parse(updatedAt)}`
const withJobTitle = (ko: string) => ({ ...webResume, profile: { ...webResume.profile, jobTitle: { ...webResume.profile.jobTitle, ko } } })

const useResumes = () => {
    const getHub = useHub()
    const ask = async (path: string, options: ApiRequest = {}) => getHub().request(path, options)

    /** Expects success and returns the data. */
    const succeed = async <T>(path: string, options: ApiRequest = {}) => {
        const { status, text, json } = await ask(path, options)
        expect([status, text]).toEqual([200, text])
        return (json as { data: T }).data
    }

    /** Expects that nothing was changed, and returns what the client hears. */
    const fail = async (path: string, options: ApiRequest = {}) => {
        const before = await getHub().readTables()
        const { status, json } = await ask(path, options)
        expect(await getHub().readTables()).toEqual(before)
        const { error } = json as Failure
        return [status, error.code, ...(error.fields ? [error.fields] : [])]
    }

    const list = async (path: string, actor: Actor) => {
        const { status, text, json } = await ask(path, { actor })
        expect([status, text]).toEqual([200, text])
        return json as Page
    }
    const listIds = async (path: string, actor: Actor) => (await list(path, actor)).data.map(({ id }) => id)

    const addResume = async (
        id: number,
        userId: string,
        type: string,
        updatedAt: string,
        { title = `이력서 ${id}`, createdAt = updatedAt }: { title?: string; createdAt?: string } = {},
    ) => {
        await getHub().sql`
            INSERT INTO resumes (id, user_id, type, title, data, is_public, created_at, updated_at)
            VALUES (${id}, ${userId}, ${type}, ${title}, ${JSON.stringify(withJobTitle(title))}, 0, ${createdAt}, ${updatedAt})`
    }
    const readShownId = async () => Number((await succeed<Shown>(SHOWN)).revision.split('.')[0])
    const setRole = async (userId: string, role: string | null) => {
        await getHub().sql`UPDATE user SET role = ${role} WHERE id = ${userId}`
    }

    /** Keeps a resume locked until all of the requests wait for it, so that none of them is over before the others begin. */
    const sendTogether = async (id: number, requests: [string, ApiRequest][], change?: (other: SQL) => Promise<unknown>) => {
        const { sql, waitFor } = getHub()
        const { answers } = await sql.begin(async (other) => {
            await other`SELECT id FROM resumes WHERE id = ${id} FOR UPDATE`
            const answers = Promise.all(requests.map(async ([path, options]) => ask(path, options)))
            await waitFor(async () => {
                const waiting: unknown[] =
                    await sql`SELECT 1 FROM performance_schema.data_locks WHERE OBJECT_SCHEMA = DATABASE() AND LOCK_STATUS = 'WAITING'`
                return waiting.length >= requests.length || undefined
            })
            await change?.(other)
            return { answers }
        })
        return answers
    }

    const setUpdatedAt = (id: number, updatedAt: string) => async (other: SQL) => other`UPDATE resumes SET updated_at = ${updatedAt} WHERE id = ${id}`

    return { getHub, ask, succeed, fail, list, listIds, addResume, readShownId, setRole, sendTogether, setUpdatedAt }
}

describe('사이트에 표시하는 이력서', () => {
    const { getHub, succeed, fail, addResume, readShownId, sendTogether, setUpdatedAt } = useResumes()
    const save = (json: Record<string, unknown>): ApiRequest => ({ method: 'PATCH', actor: 'admin', json })

    test('판 번호를 함께 준다', async () => {
        const updatedAt = '2026-01-10T00:00:00.000Z'
        expect(await succeed<Shown>(SHOWN)).toEqual({
            webResume: { profile: { firstName: '관리' }, count: 1.5 },
            updatedAt,
            revision: revisionOf(1, updatedAt),
        })
    })

    test('판 번호가 없는 옛 요청을 저장하고, 저장한 것을 돌려준다', async () => {
        const before = await succeed<Shown>(SHOWN)
        const saved = await succeed<Saved & Shown>(WEB, save(webResume))
        const webResumeWithDefaults = { ...webResume, customSections: [] }
        expect(saved).toEqual({
            success: true,
            webResume: webResumeWithDefaults,
            updatedAt: saved.updatedAt,
            revision: revisionOf(1, saved.updatedAt),
        })
        expect(saved.updatedAt > before.updatedAt).toBe(true)
        const { success: _, ...shown } = saved
        expect(await succeed<Shown>(SHOWN)).toEqual(shown)
    })

    test('읽은 뒤에 바뀌었으면 거절하고, force 면 저장한다', async () => {
        const { revision } = await succeed<Shown>(SHOWN)
        const saved = await succeed<Saved>(WEB, save({ ...withJobTitle('먼저'), revision }))
        expect(saved.revision).not.toBe(revision)
        for (const old of [revision, revisionOf(2, saved.updatedAt), '', 'abc'])
            expect(await fail(WEB, save({ ...withJobTitle('나중'), revision: old }))).toEqual(CONFLICT)
        expect(await fail(WEB, save({ ...withJobTitle('나중'), revision, force: false }))).toEqual(CONFLICT)
        await succeed<Saved>(WEB, save({ ...withJobTitle('나중'), revision, force: true }))
        expect((await succeed<Shown>(SHOWN)).webResume).toEqual({ ...withJobTitle('나중'), customSections: [] })
    })

    test('같은 판에서 함께 저장하면 하나만 받는다', async () => {
        const { revision } = await succeed<Shown>(SHOWN)
        const titles = ['동시 하나', '동시 둘', '동시 셋']
        const answers = await sendTogether(
            1,
            titles.map((title) => [WEB, save({ ...withJobTitle(title), revision })]),
        )
        expect(answers.map(({ status }) => status).toSorted()).toEqual([200, 409, 409])
        const saved = answers.find(({ status }) => status === 200)?.json as { data: Shown }
        expect((await succeed<Shown>(SHOWN)).webResume).toEqual(saved.data.webResume)
    })

    test('먼저 하던 저장이 끝나기를 기다렸다가 그 판과 비교한다', async () => {
        const { revision } = await succeed<Shown>(SHOWN)
        const [refused] = await sendTogether(1, [[WEB, save({ ...withJobTitle('늦음'), revision })]], setUpdatedAt(1, '2036-01-01 00:00:00.000'))
        expect([refused?.status, (refused?.json as Failure).error.code]).toEqual(CONFLICT)
        const [saved] = await sendTogether(1, [[WEB, save(withJobTitle('판 없음'))]], setUpdatedAt(1, '2036-01-02 00:00:00.000'))
        expect((saved?.json as { data: Saved }).data.updatedAt).toBe('2036-01-02T00:00:00.001Z')
    })

    test('기다리는 사이에 다른 이력서가 표시되면 그 이력서의 판과 비교한다', async () => {
        await setUpdatedAt(1, '2026-01-10 00:00:00.000')(getHub().sql)
        await addResume(10, 'compare-user-admin', 'web', '2026-01-09 00:00:00.000')
        const { revision } = await succeed<Shown>(SHOWN)
        expect(await readShownId()).toBe(1)
        const [refused] = await sendTogether(1, [[WEB, save({ ...withJobTitle('늦음'), revision })]], async () =>
            succeed<Saved>('/api/resume/10', save({ data: withJobTitle('다른 이력서') })),
        )
        expect([refused?.status, (refused?.json as Failure).error.code]).toEqual(CONFLICT)
        expect((await succeed<Shown>(SHOWN)).webResume).toEqual({ ...withJobTitle('다른 이력서'), customSections: [] })
    })

    test('기다리는 사이에 표시하던 이력서가 지워지면 다음 이력서에 저장한다', async () => {
        await addResume(11, 'compare-user-admin', 'web', '2036-02-01 00:00:00.000')
        expect(await readShownId()).toBe(11)
        const [saved] = await sendTogether(11, [[WEB, save(withJobTitle('남은 이력서'))]], async (other) => other`DELETE FROM resumes WHERE id = 11`)
        expect([saved?.status, await readShownId()]).toEqual([200, 10])
        expect((await succeed<Shown>(SHOWN)).webResume).toEqual({ ...withJobTitle('남은 이력서'), customSections: [] })
    })

    test('틀린 칸을 이력서와 판 번호 모두에서 찾는다', async () => {
        const wrong = { ...webResume, skillGroups: [{ ...webResume.skillGroups[0], items: [1] }], revision: 1, force: 'yes' }
        expect(await fail(WEB, save(wrong))).toEqual([
            400,
            'VALIDATION_ERROR',
            [
                { path: 'skillGroups[0].items[0]', reason: 'invalid_type' },
                { path: 'revision', reason: 'invalid_type' },
            ],
        ])
        expect(await fail(WEB, { ...save(webResume), actor: 'user' })).toEqual([403, 'FORBIDDEN'])
    })
})

describe('사이트에 표시할 이력서를 고르는 규칙', () => {
    const { fail, listIds, addResume, readShownId, setRole, list, getHub } = useResumes()

    test('관리자의 것만, 가장 나중에 고친 것을 고른다', async () => {
        await addResume(20, 'compare-user-other', 'web', '2026-03-01 00:00:00.000')
        for (const role of [null, 'user', 'editor', 'editor,operator', 'administrator', 'none,not-admin']) {
            await setRole('compare-user-other', role)
            expect([role, await readShownId()]).toEqual([role, 1])
        }
        for (const role of ['admin', 'admin,editor', 'editor,admin', 'editor,admin,operator']) {
            await setRole('compare-user-other', role)
            expect([role, await readShownId()]).toEqual([role, 20])
        }
        await addResume(21, 'compare-user-admin', 'web', '2026-03-01 00:00:00.001')
        expect(await readShownId()).toBe(21)
        await addResume(22, 'compare-user-other', 'web', '2026-03-01 00:00:00.001')
        expect(await readShownId()).toBe(22)
        await addResume(23, 'compare-user-admin', 'cv', '2026-04-01 00:00:00.000')
        expect(await readShownId()).toBe(22)
        const everybody = await list(ADMIN, 'admin')
        expect(everybody.data.filter(({ isShownOnSite }) => isShownOnSite).map(({ id }) => id)).toEqual([22])
        const own = await list('/api/resume?view=summary', 'admin')
        expect(own.data.filter(({ isShownOnSite }) => isShownOnSite)).toEqual([])
        expect(await listIds('/api/resume?view=summary', 'admin')).toEqual([23, 21, 1])
    })

    test('관리자의 것이 없으면 남의 것을 보이거나 바꾸지 않는다', async () => {
        await getHub().sql`DELETE FROM resumes WHERE user_id = 'compare-user-admin'`
        await setRole('compare-user-other', 'editor')
        expect(await fail(SHOWN)).toEqual(NOT_FOUND)
        for (const json of [webResume, { ...webResume, force: true }])
            expect(await fail(WEB, { method: 'PATCH', actor: 'admin', json })).toEqual(NOT_FOUND)
        expect((await list('/api/resume?view=summary', 'user')).data.some(({ isShownOnSite }) => isShownOnSite)).toBe(false)
    })
})

describe('내 이력서 한 건', () => {
    const { ask, succeed, fail, addResume, readShownId, sendTogether } = useResumes()
    const change = (json: Record<string, unknown>, actor: Actor = 'user'): ApiRequest => ({ method: 'PATCH', actor, json })
    const read = async (id: number, actor: Actor = 'user') => succeed<Item & { revision: string }>(`/api/resume/${id}`, { actor })

    test('판 번호와 사이트에 표시하는지를 함께 준다', async () => {
        const resume = await read(2)
        expect(resume).toEqual({
            id: 2,
            userId: 'compare-user-normal',
            type: 'web',
            title: '사용자 웹',
            data: { profile: { firstName: '사용' } },
            isPublic: true,
            isShownOnSite: false,
            createdAt: '2026-01-11T00:00:00.000Z',
            updatedAt: '2026-01-12T00:00:00.123Z',
            revision: revisionOf(2, '2026-01-12T00:00:00.123Z'),
        })
        expect(await read(1, 'admin')).toMatchObject({ id: 1, isShownOnSite: true })
    })

    test('종류마다 바른 내용을 저장한다', async () => {
        for (const [id, data] of [
            [2, webResume],
            [3, cv],
            [4, japaneseResume],
        ] as const) {
            const before = await read(id)
            const saved = await succeed<Saved>(`/api/resume/${id}`, change({ title: '고친 제목', data }))
            expect(saved).toEqual({ success: true, updatedAt: saved.updatedAt, revision: revisionOf(id, saved.updatedAt) })
            expect(saved.updatedAt > before.updatedAt).toBe(true)
            const after = await read(id)
            expect(after).toMatchObject({ title: '고친 제목', data, updatedAt: saved.updatedAt, revision: saved.revision })
        }
    })

    test('틀린 내용은 저장된 종류에서 어느 칸이 틀렸는지 알린다', async () => {
        const job = { ...Object.fromEntries(['title', 'period_from', 'period_to', 'period_span'].map((name) => [name, ''])), kind: 's3cret' }
        for (const [id, data, field] of [
            [2, { profile: {} }, { path: 'data.profile.firstName', reason: 'required' }],
            [
                2,
                { ...webResume, skillGroups: [{ name: webResume.seo.title, items: 's3cret' }] },
                { path: 'data.skillGroups[0].items', reason: 'invalid_type' },
            ],
            [3, { ...cv, jobs: [job] }, { path: 'data.jobs[0].role', reason: 'required' }],
            [4, { ...japaneseResume, gender: 's3cret' }, { path: 'data.gender', reason: 'invalid_value' }],
            [4, {}, { path: 'data.name_furigana', reason: 'required' }],
            [4, 's3cret', { path: 'data', reason: 'invalid_type' }],
        ] as const) {
            expect(await fail(`/api/resume/${id}`, change({ data }))).toEqual([400, 'VALIDATION_ERROR', [field]])
            expect((await ask(`/api/resume/${id}`, change({ data }))).text).not.toContain('s3cret')
        }
        expect(await fail('/api/resume/3', change({ title: '', revision: 1, data: cv }))).toEqual([
            400,
            'VALIDATION_ERROR',
            [
                { path: 'title', reason: 'too_short', limit: 1 },
                { path: 'revision', reason: 'invalid_type' },
            ],
        ])
    })

    test('저장된 종류와 다른 내용도 전처럼 받는다', async () => {
        await succeed<Saved>('/api/resume/4', change({ data: { ...cv, extra: 1 } }))
        expect(await read(4)).toMatchObject({ type: 'resume', data: cv })
        await succeed<Saved>('/api/resume/4', change({ data: japaneseResume }))
    })

    test('제목이나 공개 여부만 고치면 수정 시각과 판 번호가 그대로다', async () => {
        await addResume(30, 'compare-user-admin', 'web', '2026-02-01 00:00:00.000')
        expect(await readShownId()).toBe(30)
        const before = await read(1, 'admin')
        for (const json of [{ title: '제목만' }, { isPublic: true }, { title: '둘 다', isPublic: false }, { data: null }, {}]) {
            const saved = await succeed<Saved>('/api/resume/1', change(json, 'admin'))
            expect(saved).toEqual({ success: true, updatedAt: before.updatedAt, revision: before.revision })
        }
        expect(await read(1, 'admin')).toEqual({ ...before, title: '둘 다', isPublic: false, isShownOnSite: false })
        expect(await read(30, 'admin')).toMatchObject({ isShownOnSite: true })
        expect(await readShownId()).toBe(30)
        await succeed<Saved>('/api/resume/1', change({ data: webResume }, 'admin'))
        expect(await readShownId()).toBe(1)
        expect(await read(1, 'admin')).toMatchObject({ isShownOnSite: true })
        expect(await read(30, 'admin')).toMatchObject({ isShownOnSite: false })
    })

    test('읽은 뒤에 바뀌었으면 거절하고, force 면 저장한다', async () => {
        const { revision } = await read(3)
        const saved = await succeed<Saved>('/api/resume/3', change({ data: { ...cv, name: '먼저' }, revision }))
        for (const json of [{ data: cv }, { title: '제목' }, { isPublic: true }])
            expect(await fail('/api/resume/3', change({ ...json, revision }))).toEqual(CONFLICT)
        expect(await read(3)).toMatchObject({ data: { name: '먼저' }, revision: saved.revision })
        await succeed<Saved>('/api/resume/3', change({ data: { ...cv, name: '나중' }, revision, force: true }))
        expect(await read(3)).toMatchObject({ data: { name: '나중' } })
    })

    test('같은 판에서 함께 저장하면 하나만 받는다', async () => {
        const { revision } = await read(3)
        const names = ['동시 하나', '동시 둘', '동시 셋']
        const answers = await sendTogether(
            3,
            names.map((name) => ['/api/resume/3', change({ data: { ...cv, name }, revision })]),
        )
        const accepted = answers.flatMap(({ status }, index) => (status === 200 ? [names[index]] : []))
        expect(answers.map(({ status }) => status).toSorted()).toEqual([200, 409, 409])
        expect(await read(3)).toMatchObject({ data: { name: accepted[0] } })
    })

    test('남의 것과 없는 것은 내용이 틀려도 똑같이 없다고 한다', async () => {
        for (const id of [1, 999])
            for (const json of [{ title: '제목' }, { data: {} }, { data: webResume, force: true }, { title: '제목', revision: 'old' }])
                expect(await fail(`/api/resume/${id}`, change(json))).toEqual(NOT_FOUND)
        expect(await fail('/api/resume/1', { actor: 'user' })).toEqual(NOT_FOUND)
    })
})

describe('이력서 목록', () => {
    const { succeed, fail, list, listIds, addResume } = useResumes()

    test('기본 조회는 전과 같다', async () => {
        const { data, pagination } = await list('/api/resume', 'user')
        expect(data.map(({ id }) => id)).toEqual([4, 3, 2])
        expect(data.map((resume) => Object.keys(resume).toSorted())).toEqual(
            data.map(() => ['createdAt', 'data', 'id', 'isPublic', 'title', 'type', 'updatedAt', 'userId']),
        )
        expect(data[2]?.data).toEqual({ profile: { firstName: '사용' } })
        expect(pagination).toEqual({ page: 1, limit: 20, total: 3, totalPages: 1 })
        expect(await listIds('/api/resume?page=2&limit=2', 'user')).toEqual([2])
        expect(await listIds('/api/resume?type=cv&view=full', 'user')).toEqual([3])
        expect(await listIds('/api/resume', 'other')).toEqual([])
    })

    test('요약에는 내용 대신 사이트에 표시하는지가 있다', async () => {
        const { data, pagination } = await list('/api/resume?view=summary&limit=2', 'user')
        expect(data).toEqual([
            {
                id: 4,
                userId: 'compare-user-normal',
                type: 'resume',
                title: '사용자 이력',
                isPublic: false,
                isShownOnSite: false,
                createdAt: '2026-01-14T00:00:00.000Z',
                updatedAt: '2026-01-14T00:00:00.000Z',
            },
            expect.objectContaining({ id: 3, isShownOnSite: false }),
        ])
        expect(pagination).toEqual({ page: 1, limit: 2, total: 3, totalPages: 2 })
        expect((await list('/api/resume?view=summary&type=web', 'user')).data).toMatchObject([{ id: 2, isShownOnSite: false }])
    })

    test('관리자의 웹 이력서 가운데 최신 하나만 사이트에 표시한다', async () => {
        await addResume(40, 'compare-user-admin', 'web', '2026-02-01 00:00:00.000')
        const { data } = await list('/api/resume?view=summary', 'admin')
        expect(data.map(({ id, isShownOnSite }) => [id, isShownOnSite])).toEqual([
            [40, true],
            [1, false],
        ])
    })

    test('제목을 적은 그대로 찾는다', async () => {
        await addResume(41, 'compare-user-normal', 'cv', '2026-02-01 00:00:00.000', { title: '성과 100%_완료 C:\\일' })
        await addResume(42, 'compare-user-normal', 'web', '2026-02-02 00:00:00.000', { title: '성과 1000 완료' })
        for (const view of ['', '&view=summary']) {
            const find = async (q: string) => listIds(`/api/resume?q=${encodeURIComponent(q)}${view}`, 'user')
            expect(await find('성과')).toEqual([42, 41])
            expect(await find('100%')).toEqual([41])
            expect(await find('%_')).toEqual([41])
            expect(await find('C:\\')).toEqual([41])
            expect(await find("' OR 1=1 -- ")).toEqual([])
            expect(await find('관리자')).toEqual([])
            expect(await listIds(`/api/resume?q=${encodeURIComponent('성과')}&type=web${view}`, 'user')).toEqual([42])
            expect(await listIds(`/api/resume?q=${view}`, 'user')).toEqual([42, 41, 4, 3, 2])
        }
    })

    test('모르는 모양과 범위를 벗어난 쪽을 거절한다', async () => {
        for (const [query, field] of [
            ['view=short', { path: 'view', reason: 'invalid_value' }],
            ['view=summary&limit=51', { path: 'limit', reason: 'out_of_range', limit: 50 }],
            ['view=summary&page=0', { path: 'page', reason: 'out_of_range', limit: 1 }],
        ] as const)
            expect(await fail(`/api/resume?${query}`, { actor: 'user' })).toEqual([400, 'VALIDATION_ERROR', [field]])
        expect(await listIds('/api/resume?view=summary&limit=50', 'other')).toEqual([])
    })

    test('나중에 고친 것부터 보이고, 고친 시각이 같으면 id 가 큰 것을 먼저 보인다', async () => {
        for (const [id, updatedAt, createdAt] of [
            [45, '2026-03-03 00:00:00.000', '2026-01-01 00:00:00.000'],
            [46, '2026-03-01 00:00:00.000', '2026-01-03 00:00:00.000'],
            [47, '2026-03-02 00:00:00.000', '2026-01-04 00:00:00.000'],
            [48, '2026-03-02 00:00:00.000', '2026-01-02 00:00:00.000'],
        ] as const)
            await addResume(id, 'compare-user-other', 'cv', updatedAt, { createdAt })
        for (const query of ['', '?view=summary']) expect(await listIds(`/api/resume${query}`, 'other')).toEqual([45, 48, 47, 46])
        await succeed<Saved>('/api/resume/46', { method: 'PATCH', actor: 'other', json: { data: cv } })
        for (const query of ['', '?view=summary']) expect(await listIds(`/api/resume${query}`, 'other')).toEqual([46, 45, 48, 47])
    })
})

describe('이력서 관리', () => {
    const { ask, succeed, fail, list, listIds, addResume, readShownId, sendTogether, setUpdatedAt } = useResumes()
    const shown = {
        id: 1,
        userId: 'compare-user-admin',
        userEmail: 'admin@example.test',
        type: 'web',
        title: '관리자 웹',
        isPublic: false,
        isShownOnSite: true,
        createdAt: '2026-01-10T00:00:00.000Z',
        updatedAt: '2026-01-10T00:00:00.000Z',
    }
    const change = (json: unknown): ApiRequest => ({ method: 'PATCH', actor: 'admin', json })
    const remove: ApiRequest = { method: 'DELETE', actor: 'admin' }

    test('모든 사용자의 것을 나중에 만든 것부터 보인다', async () => {
        const { data, pagination } = await list(ADMIN, 'admin')
        expect(data.map(({ id }) => id)).toEqual([4, 3, 2, 1])
        expect(data[3]).toEqual(shown)
        expect(data.map(({ isShownOnSite }) => isShownOnSite)).toEqual([false, false, false, true])
        expect(pagination).toEqual({ page: 1, limit: 20, total: 4, totalPages: 1 })
        const last = await list(`${ADMIN}?page=2&limit=3`, 'admin')
        expect([last.data.map(({ id }) => id), last.pagination]).toEqual([[1], { page: 2, limit: 3, total: 4, totalPages: 2 }])
    })

    test('조건으로 거른다', async () => {
        for (const [query, ids] of [
            ['q=웹', [2, 1]],
            ['type=cv', [3]],
            ['isPublic=true', [2]],
            ['isPublic=false&type=web', [1]],
            ['userId=compare-user-normal', [4, 3, 2]],
            ['userId=compare-user-normal&q=웹&type=web&isPublic=true', [2]],
            ['userId=nobody', []],
            ['q=%', []],
            ['limit=100', [4, 3, 2, 1]],
        ] as const)
            expect([query, await listIds(`${ADMIN}?${encodeURI(query)}`, 'admin')]).toEqual([query, [...ids]])
        for (const [query, field] of [
            ['type=none', { path: 'type', reason: 'invalid_value' }],
            ['isPublic=maybe', { path: 'isPublic', reason: 'invalid_format' }],
            ['limit=101', { path: 'limit', reason: 'out_of_range', limit: 100 }],
        ] as const)
            expect(await fail(`${ADMIN}?${query}`, { actor: 'admin' })).toEqual([400, 'VALIDATION_ERROR', [field]])
    })

    test('상세에는 내용이 있다', async () => {
        expect(await succeed<Item>(`${ADMIN}/1`, { actor: 'admin' })).toEqual({
            ...shown,
            data: { profile: { firstName: '관리' }, count: 1.5 },
        })
        expect(await succeed<Item>(`${ADMIN}/2`, { actor: 'admin' })).toMatchObject({ userEmail: 'user@example.test', isShownOnSite: false })
        expect(await fail(`${ADMIN}/999`, { actor: 'admin' })).toEqual(NOT_FOUND)
        expect(await fail(`${ADMIN}/abc`, { actor: 'admin' })).toEqual([400, 'VALIDATION_ERROR', [{ path: 'id', reason: 'invalid_format' }]])
    })

    test('공개 여부를 보낸 값으로 정하고, 사이트에 나오는 이력서는 그대로다', async () => {
        await addResume(50, 'compare-user-admin', 'web', '2026-01-09 00:00:00.000')
        for (const isPublic of [true, true, false]) {
            const changed = await succeed<Item>(`${ADMIN}/50`, change({ isPublic }))
            expect(changed).toMatchObject({ id: 50, isPublic, isShownOnSite: false, updatedAt: '2026-01-09T00:00:00.000Z' })
            expect(changed.data).toBeUndefined()
            expect(await readShownId()).toBe(1)
        }
        expect(await succeed<Item>(`${ADMIN}/1`, change({ isPublic: true }))).toEqual({ ...shown, isPublic: true })
        expect(await fail(`${ADMIN}/999`, change({ isPublic: true }))).toEqual(NOT_FOUND)
        for (const [json, reason] of [
            [{}, 'required'],
            [{ isPublic: null }, 'invalid_type'],
            [{ isPublic: 'true' }, 'invalid_type'],
        ] as const)
            expect(await fail(`${ADMIN}/1`, change(json))).toEqual([400, 'VALIDATION_ERROR', [{ path: 'isPublic', reason }]])
    })

    test('사이트에 표시 중인 이력서는 force 가 있어야 지운다', async () => {
        for (const query of ['', '?force=false']) expect(await fail(`${ADMIN}/1${query}`, remove)).toEqual([409, 'RESUME_SHOWN_ON_SITE'])
        expect(await fail(`${ADMIN}/1?force=maybe`, remove)).toEqual([400, 'VALIDATION_ERROR', [{ path: 'force', reason: 'invalid_format' }]])
        expect(await succeed<unknown>(`${ADMIN}/2`, remove)).toEqual({ id: 2 })
        expect(await succeed<unknown>(`${ADMIN}/1?force=true`, remove)).toEqual({ id: 1 })
        expect(await readShownId()).toBe(50)
        expect(await fail(`${ADMIN}/50`, remove)).toEqual([409, 'RESUME_SHOWN_ON_SITE'])
        for (const query of ['', '?force=true']) expect(await fail(`${ADMIN}/1${query}`, remove)).toEqual(NOT_FOUND)
    })

    test('지우려는 사이에 사이트에 표시하는 이력서가 되면 지우지 않는다', async () => {
        await addResume(51, 'compare-user-admin', 'web', '2026-01-08 00:00:00.000')
        const [answer] = await sendTogether(51, [[`${ADMIN}/51`, remove]], setUpdatedAt(51, '2026-02-01 00:00:00.000'))
        expect([answer?.status, (answer?.json as Failure).error.code]).toEqual([409, 'RESUME_SHOWN_ON_SITE'])
        expect(await readShownId()).toBe(51)
        await succeed<unknown>(`${ADMIN}/51?force=true`, remove)
    })

    test('같은 이력서를 여러 곳에서 고치고 지워도 서로 막히지 않는다', async () => {
        const save = async (path: string, json: unknown) => ask(path, change(json))
        const edits = Array.from({ length: PARALLEL }, async (_, index) =>
            Promise.all([
                save(WEB, withJobTitle(`사이트 ${index}`)),
                save('/api/resume/50', { data: withJobTitle(`본인 ${index}`) }),
                save(`${ADMIN}/50`, { isPublic: index % 2 === 0 }),
                ask(`${ADMIN}/50`, remove),
            ]),
        )
        const statuses = (await Promise.all(edits)).map((answers) => answers.map(({ status }) => status))
        expect(statuses).toEqual(statuses.map(() => [200, 200, 200, 409]))
        expect(await readShownId()).toBe(50)
    })

    test('고친 시각이나 id 와 상관없이 나중에 만든 것부터 보이고, 만든 시각이 같으면 id 가 큰 것을 먼저 보인다', async () => {
        for (const [id, userId, updatedAt, createdAt] of [
            [60, 'compare-user-other', '2026-05-03 00:00:00.000', '2026-03-01 00:00:00.000'],
            [61, 'compare-user-normal', '2026-05-01 00:00:00.000', '2026-03-03 00:00:00.000'],
            [62, 'compare-user-other', '2026-05-02 00:00:00.000', '2026-03-02 00:00:00.000'],
            [63, 'compare-user-admin', '2026-04-30 00:00:00.000', '2026-03-02 00:00:00.000'],
        ] as const)
            await addResume(id, userId, 'cv', updatedAt, { title: `순서 ${id}`, createdAt })
        expect(await listIds(`${ADMIN}?${encodeURI('q=순서')}`, 'admin')).toEqual([61, 63, 62, 60])
    })
})

describe('옛 관리 화면', () => {
    const { getHub, succeed } = useResumes()
    const read = async () => succeed<Item>('/api/resume/3', { actor: 'user' })
    const submit = async (fields: Record<string, string>) => {
        const { headers } = await getHub().request('/manage/resume/3/update', {
            method: 'POST',
            actor: 'user',
            headers: { 'content-type': 'application/x-www-form-urlencoded' },
            body: new URLSearchParams({ _csrf: createCsrfToken('user'), ...fields }).toString(),
        })
        return headers.get('location')
    }

    test('목록과 수정이 그대로 된다', async () => {
        const before = await read()
        expect(await submit({ title: '화면에서 고침', isPublic: 'true', data: '' })).toBe('/manage/resume/3?flash=ok')
        expect(await read()).toMatchObject({ title: '화면에서 고침', isPublic: true, data: { name: '이름' }, updatedAt: before.updatedAt })
        expect(await submit({ title: '내용까지', data: JSON.stringify(cv) })).toBe('/manage/resume/3?flash=ok')
        const after = await read()
        expect(after).toMatchObject({ title: '내용까지', isPublic: false, data: cv })
        expect(after.updatedAt > before.updatedAt).toBe(true)
        expect(await submit({ title: '틀린 내용', data: '{"name":1}' })).toContain('flash=err')
        expect(await read()).toEqual(after)
        const page = await getHub().request('/manage/resume?type=cv', { actor: 'user' })
        expect([page.status, page.text.includes('내용까지'), page.text.includes('사용자 웹')]).toEqual([200, true, false])
    })
})
