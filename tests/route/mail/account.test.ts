import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createMailAccountRoute } from '../../../route/mail/account'
import { createAppError } from '../../../lib/error'

const mockAccount = {
    id: 1,
    provider: 'gmail',
    email: 'test@gmail.com',
    displayName: null,
    signature: '-- \nHyunseok',
    isActive: true,
    lastSyncAt: new Date(),
    lastSyncStatus: 'success',
    createdAt: new Date(),
    updatedAt: new Date(),
}

const createMockDeps = () => ({
    mailAccountService: {
        list: mock(() => Promise.resolve([mockAccount])),
        getById: mock((id: number) => {
            if (id === 1) return Promise.resolve(mockAccount)
            throw { code: 'MAIL_ACCOUNT_NOT_FOUND', message: '메일 계정을 찾을 수 없습니다', statusCode: 404 }
        }),
        create: mock(() => Promise.resolve({ id: 2 })),
        update: mock(() => Promise.resolve()),
        remove: mock(() => Promise.resolve()),
        reorder: mock(() => Promise.resolve()),
        testConnection: mock(() => Promise.resolve({ success: true })),
    },
    getSession: mock(() => Promise.resolve({ user: { id: 'user-1', name: 'Test', email: 'test@test.com', role: 'user', image: null } })),
})

const createApp = (deps = createMockDeps()) => {
    const app = new Hono()
    app.route('/mail/accounts', createMailAccountRoute(deps))
    return { app, deps }
}

describe('GET /mail/accounts', () => {
    test('계정 목록을 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(body.data).toHaveLength(1)
        expect(body.data[0].signature).toBe('-- \nHyunseok')
    })

    test('인증 없으면 401을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)
        const res = await app.request('/mail/accounts')
        expect(res.status).toBe(401)
    })
})

const putOrder = (app: ReturnType<typeof createApp>['app'], body: unknown) =>
    app.request('/mail/accounts/order', {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
    })

describe('PUT /mail/accounts/order', () => {
    test('순서를 저장하고 updated: true 를 반환한다', async () => {
        const { app, deps } = createApp()
        const res = await putOrder(app, { accountIds: [2, 1] })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body).toEqual({ success: true, data: { updated: true } })
        expect(deps.mailAccountService.reorder).toHaveBeenCalledWith('user-1', { accountIds: [2, 1] })
    })

    test('순서 저장만 호출하고 다른 계정 메서드는 호출하지 않는다', async () => {
        const { app, deps } = createApp()
        const res = await putOrder(app, { accountIds: [1] })
        expect(res.status).toBe(200)
        expect(deps.mailAccountService.reorder).toHaveBeenCalledTimes(1)
        expect(deps.mailAccountService.getById).not.toHaveBeenCalled()
        expect(deps.mailAccountService.update).not.toHaveBeenCalled()
        expect(deps.mailAccountService.remove).not.toHaveBeenCalled()
    })

    test('인증 없으면 401을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)
        const res = await putOrder(app, { accountIds: [1] })
        expect(res.status).toBe(401)
        expect(deps.mailAccountService.reorder).not.toHaveBeenCalled()
    })

    test('잘못된 바디는 400을 반환한다', async () => {
        const { app, deps } = createApp()
        const invalidBodies = [
            {},
            { accountIds: [] },
            { accountIds: [1, 1] },
            { accountIds: [0] },
            { accountIds: Array.from({ length: 11 }, (_, index) => index + 1) },
        ]
        for (const body of invalidBodies) {
            const res = await putOrder(app, body)
            expect(res.status).toBe(400)
        }
        expect(deps.mailAccountService.reorder).not.toHaveBeenCalled()
    })

    test('사용자 계정 집합과 다르면 404 MAIL_ACCOUNT_NOT_FOUND 를 반환한다', async () => {
        const deps = createMockDeps()
        deps.mailAccountService.reorder = mock(() => Promise.reject(createAppError('MAIL_ACCOUNT_NOT_FOUND')))
        const { app } = createApp(deps)
        const res = await putOrder(app, { accountIds: [1, 99] })
        expect(res.status).toBe(404)
        const body = await res.json()
        expect(body.success).toBe(false)
        expect(body.error.code).toBe('MAIL_ACCOUNT_NOT_FOUND')
    })
})

describe('GET /mail/accounts/:accountId', () => {
    test('계정 상세를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts/1')
        expect(res.status).toBe(200)
    })

    test('없는 계정은 404를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts/999')
        expect(res.status).toBe(404)
    })
})

describe('POST /mail/accounts', () => {
    test('계정을 생성한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ provider: 'gmail', email: 'new@gmail.com' }),
        })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
    })

    test('이미 연결된 계정이면 409를 반환한다', async () => {
        const deps = createMockDeps()
        deps.mailAccountService.create = mock(() => Promise.reject(createAppError('MAIL_ACCOUNT_ALREADY_EXISTS')))
        const { app } = createApp(deps)
        const res = await app.request('/mail/accounts', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ provider: 'gmail', email: 'dup@gmail.com' }),
        })

        expect(res.status).toBe(409)
        const body = await res.json()
        expect(body.success).toBe(false)
        expect(body.error.code).toBe('MAIL_ACCOUNT_ALREADY_EXISTS')
    })

    test('잘못된 요청은 400을 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ provider: 'invalid', email: 'bad' }),
        })
        expect(res.status).toBe(400)
    })
})

describe('PATCH /mail/accounts/:accountId', () => {
    test('계정을 수정한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ displayName: 'New Name' }),
        })
        expect(res.status).toBe(200)
    })

    test('signature를 수정한다', async () => {
        const { app, deps } = createApp()
        const res = await app.request('/mail/accounts/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ signature: '-- \nNew sig' }),
        })
        expect(res.status).toBe(200)
        expect(deps.mailAccountService.update).toHaveBeenCalledWith(1, 'user-1', expect.objectContaining({ signature: '-- \nNew sig' }))
    })

    test('displayName 에 null 을 보내면 이름을 지우도록 null 을 그대로 넘긴다', async () => {
        const { app, deps } = createApp()
        const res = await app.request('/mail/accounts/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ displayName: null }),
        })
        expect(res.status).toBe(200)
        expect(await res.json()).toEqual({ success: true, data: { updated: true } })
        expect(deps.mailAccountService.update).toHaveBeenCalledWith(1, 'user-1', { displayName: null })
    })
})

describe('DELETE /mail/accounts/:accountId', () => {
    test('계정을 삭제한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts/1', { method: 'DELETE' })
        expect(res.status).toBe(200)
    })
})

describe('POST /mail/accounts/:accountId/test', () => {
    test('연결 테스트 결과를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/mail/accounts/1/test', { method: 'POST' })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.success).toBe(true)
    })
})
