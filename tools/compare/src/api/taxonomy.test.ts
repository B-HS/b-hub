import { describe, expect, test } from 'bun:test'
import { BLOG_ORIGIN } from './request'
import { useHub } from './server'

describe.each([
    ['태그', '/api/blog/tags', 'tag', 'tagId', 'tags', 'uq_tags_tag'],
    ['카테고리', '/api/blog/categories', 'category', 'categoryId', 'categories', 'uq_categories_category'],
] as const)('%s 만들기', (_, path, field, idField, table, constraint) => {
    const getHub = useHub()
    const create = async (name: string) => {
        const { status, json } = await getHub().request(path, { method: 'POST', actor: 'editor', origin: BLOG_ORIGIN, json: { [field]: name } })
        return { status, item: (json as { data: Record<string, unknown> }).data }
    }
    const countAll = async () => {
        const [row]: { total: number | string }[] = await getHub().sql.unsafe(`SELECT COUNT(*) AS total FROM ${table}`)
        return Number(row?.total)
    }
    const known = field === 'tag' ? 'rust' : '개발'

    test('있는 이름이면 그 항목을 준다', async () => {
        const total = await countAll()
        const existing = await create(known)
        expect(existing).toMatchObject({ status: 200, item: { [idField]: 1, [field]: known } })
        const [first, second] = [await create('새 이름'), await create('새 이름')]
        expect(first.status).toBe(200)
        expect(second).toEqual(first)
        expect(await countAll()).toBe(total + 1)
    })

    test('대소문자만 다른 이름은 같은 이름이다', async () => {
        const created = await create('Web Assembly')
        expect(await create('web assembly')).toEqual(created)
        expect(created.item[field]).toBe('Web Assembly')
        expect((await create('web')).item[idField]).not.toBe(created.item[idField])
    })

    test('탁점과 악센트가 다른 이름은 다른 이름이다', async () => {
        const names = ['バス', 'パス', 'ハス', 'cafe', 'café']
        const createAll = async () => {
            const answers: Awaited<ReturnType<typeof create>>[] = []
            for (const name of names) answers.push(await create(name))
            return answers
        }
        const created = await createAll()
        expect(created.map(({ status, item }) => [status, item[field]])).toEqual(names.map((name) => [200, name]))
        expect(new Set(created.map(({ item }) => item[idField])).size).toBe(names.length)
        expect(await createAll()).toEqual(created)
        expect((await create(`${known} é`)).item[idField]).not.toBe((await create(`${known} e`)).item[idField])
    })

    test('찾은 뒤에 다른 요청이 먼저 넣었으면 그 항목을 준다', async () => {
        const { sql, waitFor } = getHub()
        const total = await countAll()
        // The other request has added the name but not finished, so this one does not find it and has to wait when it adds it as well.
        const { answer } = await sql.begin(async (other) => {
            await other.unsafe(`INSERT INTO ${table} (${field}) VALUES ('동시에')`)
            const answer = create('동시에')
            await waitFor(async () => {
                const waiting: unknown[] = await sql`SELECT 1 FROM performance_schema.data_lock_waits`
                return waiting.length > 0 || undefined
            })
            return { answer }
        })
        const [added]: Record<string, unknown>[] = await sql.unsafe(`SELECT ${idField} FROM ${table} WHERE ${field} = '동시에'`)
        expect(await answer).toMatchObject({ status: 200, item: { [idField]: added?.[idField], [field]: '동시에' } })
        expect(await countAll()).toBe(total + 1)
    })

    test('유일 제약이 없고 조합 규칙이 옛것인 DB 에서도 같다', async () => {
        await getHub().sql.unsafe(`ALTER TABLE ${table} DROP INDEX ${constraint}`)
        await getHub().sql.unsafe(`ALTER TABLE ${table} MODIFY ${field} varchar(255) COLLATE utf8mb4_0900_ai_ci NOT NULL`)
        expect((await create('ガード')).item[idField]).not.toBe((await create('カード')).item[idField])
        expect(await create('GARDE')).toEqual(await create('garde'))
        const created = await create('제약 없이')
        expect(await create('제약 없이')).toEqual(created)
        expect((await create(known)).item[idField]).toBe(1)
        await getHub().sql.unsafe(`INSERT INTO ${table} (${field}) VALUES ('제약 없이')`)
        expect(await create('제약 없이')).toEqual(created)
    })
})

describe('검색', () => {
    const getHub = useHub()

    test('제목과 본문처럼 태그의 악센트도 가리지 않는다', async () => {
        await getHub().sql`UPDATE tags SET tag = 'Résumé' WHERE tagId = 2`
        const find = async (query: string) => {
            const { json } = await getHub().request(`/api/blog/posts?${query}`)
            return (json as { data: { postId: number }[] }).data.map(({ postId }) => postId)
        }
        const tagged = await find('tagId=2')
        expect(tagged.length).toBeGreaterThan(0)
        expect(await find('keyword=resume')).toEqual(tagged)
    })
})

describe('숨긴 카테고리', () => {
    const getHub = useHub()
    const create = async (category: string) => {
        const response = await getHub().request('/api/blog/categories', { method: 'POST', actor: 'admin', json: { category } })
        return [response.status, (response.json as { data: unknown }).data]
    }

    test('같은 이름이면 숨긴 채로 알려 준다', async () => {
        const before = await getHub().readTables()
        expect(await create('숨김')).toEqual([200, { categoryId: 3, category: '숨김', isHide: true }])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('보이는 것이 함께 있으면 보이는 것을 준다', async () => {
        await getHub().sql`ALTER TABLE categories DROP INDEX uq_categories_category`
        await getHub().sql`INSERT INTO categories (categoryId, category, isHide) VALUES (90, '숨김', 0)`
        expect(await create('숨김')).toEqual([200, { categoryId: 90, category: '숨김', isHide: false }])
    })
})
