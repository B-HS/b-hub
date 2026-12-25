import { describe, expect, test } from 'bun:test'
import { createBlogClient, waitForLocks } from './blog-client'
import { useHub } from './server'

const useUsers = () => {
    const getHub = useHub()
    const readIds = async () => {
        const rows: { id: string }[] = await getHub().sql`SELECT id FROM user WHERE FIND_IN_SET('admin', role) ORDER BY id`
        return rows.map(({ id }) => id)
    }
    return { getHub, readAdministrators: readIds, ...createBlogClient(getHub) }
}

describe('사용자 삭제', () => {
    const { getHub, asAdmin, readAdministrators } = useUsers()

    test('자기 자신은 지우지 못한다', async () => {
        await getHub().sql`UPDATE user SET role = 'admin' WHERE id = 'compare-user-other'`
        const before = await getHub().readTables()
        for (const id of ['compare-user-admin', 'COMPARE-User-Admin'])
            expect(await asAdmin('DELETE', `/admin/users/${id}`)).toMatchObject({ status: 400, fields: [{ path: 'id', reason: 'invalid_value' }] })
        expect(await getHub().readTables()).toEqual(before)
    })

    test('다른 사용자와 다른 관리자는 전처럼 지우고, 없는 사용자의 응답도 그대로다', async () => {
        for (const id of ['compare-user-normal', 'compare-user-other', 'nobody'])
            expect(await asAdmin('DELETE', `/admin/users/${id}`)).toMatchObject({ status: 200, data: { id } })
        const users: unknown[] = await getHub().sql`SELECT 1 FROM user WHERE id IN ('compare-user-normal', 'compare-user-other')`
        expect(users).toEqual([])
        expect(await readAdministrators()).toEqual(['compare-user-admin'])
    })
})

describe('두 관리자가 서로를 동시에 지울 때', () => {
    const { getHub, asAdmin, asEditor, readAdministrators } = useUsers()

    test('로그인할 수 있는 관리자가 한 명은 남는다', async () => {
        const { sql } = getHub()
        await sql`UPDATE user SET role = 'user,admin' WHERE id = 'compare-user-editor'`
        await sql`UPDATE user SET role = 'admin' WHERE id = 'compare-user-banned'`
        const { answers } = await sql.begin(async (other) => {
            await other`SELECT id FROM user FOR UPDATE`
            const answers = Promise.all([
                asAdmin('DELETE', '/admin/users/compare-user-editor'),
                asEditor('DELETE', '/admin/users/compare-user-admin'),
            ])
            await waitForLocks(getHub(), 2)
            return { answers }
        })
        const results = await answers
        expect(results.map(({ status, code }) => [status, code]).toSorted()).toEqual([
            [200, undefined],
            [409, 'LAST_ADMIN'],
        ])
        const left = results[0]?.status === 200 ? 'compare-user-admin' : 'compare-user-editor'
        expect(await readAdministrators()).toEqual([left, 'compare-user-banned'].toSorted())
    })
})
