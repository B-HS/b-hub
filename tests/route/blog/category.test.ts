import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createCategoryRoute } from '../../../route/blog/category'

const createMockDb = () => ({
    getCategoryList: mock(() => Promise.resolve([{ categoryId: 1, category: 'Tech', isHide: false, postCount: 3 }])),
    createCategory: mock((category: string) => Promise.resolve({ categoryId: 2, category, isHide: false })),
})

const adminSession = { user: { id: 'user-1', role: 'admin' } }
const userSession = { user: { id: 'user-2', role: 'user' } }

const createApp = (db = createMockDb(), session: typeof adminSession | null = adminSession) => {
    const app = new Hono()
    const getSession = mock(() => Promise.resolve(session))
    app.route('/blog/categories', createCategoryRoute({ db, getSession }))
    return { app, db, getSession }
}

describe('GET /blog/categories', () => {
    test('카테고리 목록을 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/categories')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.categories).toHaveLength(1)
    })

    test('항목은 기존 키 뒤에 공개 글 수 postCount 를 붙이고 세션 없이도 같은 응답이다', async () => {
        const { app, getSession } = createApp(createMockDb(), null)

        const body = await (await app.request('/blog/categories')).json()

        expect(Object.keys(body.data)).toEqual(['categories'])
        expect(Object.keys(body.data.categories[0])).toEqual(['categoryId', 'category', 'isHide', 'postCount'])
        expect(body.data.categories[0]).toEqual({ categoryId: 1, category: 'Tech', isHide: false, postCount: 3 })
        expect(getSession).not.toHaveBeenCalled()
    })
})

describe('POST /blog/categories', () => {
    test('관리자가 카테고리를 생성한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/categories', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ category: 'DevOps' }),
        })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.category).toBe('DevOps')
    })

    test('인증 없으면 401을 반환한다', async () => {
        const { app } = createApp(createMockDb(), null)
        const res = await app.request('/blog/categories', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ category: 'DevOps' }),
        })
        expect(res.status).toBe(401)
    })

    test('관리자가 아니면 403을 반환한다', async () => {
        const { app } = createApp(createMockDb(), userSession)
        const res = await app.request('/blog/categories', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ category: 'DevOps' }),
        })
        expect(res.status).toBe(403)
    })

    test('빈 카테고리명은 에러를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/categories', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ category: '' }),
        })
        expect(res.status).not.toBe(200)
    })
})
