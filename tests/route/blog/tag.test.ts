import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createTagRoute } from '../../../route/blog/tag'

const createMockDb = () => ({
    getTagList: mock((_options: { publicOnly: boolean }) => Promise.resolve([{ tagId: 1, tag: 'TypeScript', postCount: 4 }])),
    createTag: mock((tag: string) => Promise.resolve({ tagId: 2, tag })),
})

const adminSession = { user: { id: 'user-1', role: 'admin' } }
const userSession = { user: { id: 'user-2', role: 'user' } }

const createApp = (db = createMockDb(), session: typeof adminSession | null = adminSession) => {
    const app = new Hono()
    const getSession = mock(() => Promise.resolve(session))
    app.route('/blog/tags', createTagRoute({ db, getSession }))
    return { app, db, getSession }
}

describe('GET /blog/tags', () => {
    test('태그 목록을 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/tags')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.tags).toHaveLength(1)
    })

    test('항목은 기존 키 뒤에 공개 글 수 postCount 를 붙인다', async () => {
        const { app } = createApp(createMockDb(), null)

        const body = await (await app.request('/blog/tags')).json()

        expect(Object.keys(body.data)).toEqual(['tags'])
        expect(Object.keys(body.data.tags[0])).toEqual(['tagId', 'tag', 'postCount'])
        expect(body.data.tags[0]).toEqual({ tagId: 1, tag: 'TypeScript', postCount: 4 })
    })

    test('손님 · 일반 사용자는 공개 글이 붙은 태그만 받는다(비공개 글에만 쓰인 태그 이름을 숨김)', async () => {
        for (const session of [null, userSession]) {
            const { app, db } = createApp(createMockDb(), session)

            await app.request('/blog/tags')

            expect(db.getTagList).toHaveBeenCalledWith({ publicOnly: true })
        }
    })

    test('admin 은 공개 글이 없는 태그까지 전부 받는다(에디터 태그 선택용)', async () => {
        const { app, db } = createApp()

        await app.request('/blog/tags')

        expect(db.getTagList).toHaveBeenCalledWith({ publicOnly: false })
    })
})

describe('POST /blog/tags', () => {
    test('관리자가 태그를 생성한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/tags', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ tag: 'React' }),
        })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.tag).toBe('React')
    })

    test('인증 없으면 401을 반환한다', async () => {
        const { app } = createApp(createMockDb(), null)
        const res = await app.request('/blog/tags', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ tag: 'React' }),
        })
        expect(res.status).toBe(401)
    })

    test('관리자가 아니면 403을 반환한다', async () => {
        const { app } = createApp(createMockDb(), userSession)
        const res = await app.request('/blog/tags', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ tag: 'React' }),
        })
        expect(res.status).toBe(403)
    })
})
