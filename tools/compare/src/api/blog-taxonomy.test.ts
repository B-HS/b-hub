import { describe, expect, test } from 'bun:test'
import { createBlogClient, waitForLocks } from './blog-client'
import { useHub } from './server'

type Category = { categoryId: number; category: string; isHide: boolean; postCount?: number; totalPostCount?: number }
type Content = { title: string; description: string; categoryId: number | null; tagIds: number[] }

const FLAGS = { isNotice: false, isHide: false, isComment: true }
const CONTENT: Content = { title: '제목', description: '본문', categoryId: 1, tagIds: [] }
const DUPLICATE_KINDS = [
    ['카테고리', '/admin/categories/2', 'category', 'BLOG_CATEGORY_DUPLICATE', '개발'],
    ['태그', '/admin/tags/2', 'tag', 'BLOG_TAG_DUPLICATE', 'rust'],
] as const

describe('카테고리 목록', () => {
    const getHub = useHub()
    const { asEditor, send } = createBlogClient(getHub)
    const list = async () => (await asEditor<{ categories: Category[] }>('GET', '/admin/categories')).data.categories

    test('숨긴 카테고리와, 공개된 글과 모든 글의 수를 준다', async () => {
        expect(await list()).toEqual([
            { categoryId: 1, category: '개발', isHide: false, postCount: 3, totalPostCount: 3 },
            { categoryId: 2, category: '일상', isHide: false, postCount: 1, totalPostCount: 3 },
            { categoryId: 3, category: '숨김', isHide: true, postCount: 0, totalPostCount: 0 },
        ])
    })

    test('초안은 모든 글의 수에만 들어가고, 공개 목록은 그대로다', async () => {
        const before = await send('GET', '/categories')
        await getHub().sql`UPDATE posts SET categoryId = 1 WHERE postId = 4`
        expect((await list())[0]).toMatchObject({ postCount: 3, totalPostCount: 4 })
        expect((await send('GET', '/categories')).data).toEqual(before.data)
        expect(before.text).not.toContain('totalPostCount')
    })
})

describe('이름 바꾸기와 숨기기', () => {
    const getHub = useHub()
    const { asEditor, send } = createBlogClient(getHub)

    test('보낸 것만 바꾼다', async () => {
        const change = async (json: Record<string, unknown>) => (await asEditor<Category>('PATCH', '/admin/categories/2', json)).data
        expect(await change({ isHide: true })).toEqual({ categoryId: 2, category: '일상', isHide: true })
        const visible = await send<{ categories: Category[] }>('GET', '/categories')
        expect(visible.data.categories.map(({ categoryId }) => categoryId)).toEqual([1])
        expect(await change({ category: '  하루  ' })).toEqual({ categoryId: 2, category: '하루', isHide: true })
        expect(await change({})).toEqual({ categoryId: 2, category: '하루', isHide: true })
        expect(await change({ category: '하루', isHide: false })).toEqual({ categoryId: 2, category: '하루', isHide: false })
        const [row] = await getHub().sql`SELECT category, isHide FROM categories WHERE categoryId = 2`
        expect(row).toEqual({ category: '하루', isHide: 0 })
        expect((await asEditor('PATCH', '/admin/tags/3', { tag: ' 새 태그 ' })).data).toEqual({ tagId: 3, tag: '새 태그' })
    })

    test('자기 이름의 대소문자는 바꿀 수 있다', async () => {
        expect((await asEditor('PATCH', '/admin/tags/1', { tag: 'Rust' })).data).toEqual({ tagId: 1, tag: 'Rust' })
        expect((await asEditor('PATCH', '/admin/tags/1', { tag: 'rust' })).data).toEqual({ tagId: 1, tag: 'rust' })
    })

    test('없는 항목은 404 다', async () => {
        const answers = [
            await asEditor('PATCH', '/admin/categories/999', { isHide: true }),
            await asEditor('PATCH', '/admin/categories/999', { category: '개발' }),
            await asEditor('PATCH', '/admin/tags/999', { tag: 'rust' }),
        ]
        expect(answers.map(({ status, code }) => [status, code])).toEqual([
            [404, 'BLOG_CATEGORY_NOT_FOUND'],
            [404, 'BLOG_CATEGORY_NOT_FOUND'],
            [404, 'NOT_FOUND'],
        ])
    })

    test.each(DUPLICATE_KINDS)('%s: 빈 이름과 긴 이름을 거절한다', async (_, path, field) => {
        const before = await getHub().readTables()
        for (const [name, reason, limit] of [
            ['', 'too_short', 1],
            [' \t　', 'too_short', 1],
            ['가'.repeat(256), 'too_long', 255],
        ] as const)
            expect(await asEditor('PATCH', path, { [field]: name })).toMatchObject({ status: 400, fields: [{ path: field, reason, limit }] })
        expect(await getHub().readTables()).toEqual(before)
        expect((await asEditor('PATCH', path, { [field]: ` ${'가'.repeat(255)} ` })).status).toBe(200)
    })

    test.each(DUPLICATE_KINDS)('%s: 있는 이름으로 바꾸면 409 다', async (_, path, field, code, taken) => {
        const before = await getHub().readTables()
        for (const name of [taken, ` ${taken} `, taken.toUpperCase()])
            expect(await asEditor('PATCH', path, { [field]: name })).toMatchObject({ status: 409, code })
        expect(await getHub().readTables()).toEqual(before)
    })

    test.each(DUPLICATE_KINDS)('%s: 찾은 뒤에 다른 요청이 그 이름을 먼저 쓰면 409 다', async (_, path, field, code) => {
        // The other request has not finished, so this one does not find the name and has to wait when it takes it as well.
        const { answer } = await getHub().sql.begin(async (other) => {
            await other.unsafe(`INSERT INTO ${field === 'tag' ? 'tags' : 'categories'} (${field}) VALUES ('동시에')`)
            const answer = asEditor('PATCH', path, { [field]: '동시에' })
            await waitForLocks(getHub())
            return { answer }
        })
        expect(await answer).toMatchObject({ status: 409, code })
    })
})

describe('유일 제약이 없는 DB', () => {
    const getHub = useHub()
    const { asEditor } = createBlogClient(getHub)

    test('있는 이름은 409 이고, 이미 겹친 항목도 이름을 그대로 두면 숨길 수 있다', async () => {
        const { sql } = getHub()
        await sql`ALTER TABLE categories DROP INDEX uq_categories_category`
        await sql`ALTER TABLE tags DROP INDEX uq_tags_tag`
        expect(await asEditor('PATCH', '/admin/categories/2', { category: '개발' })).toMatchObject({ status: 409, code: 'BLOG_CATEGORY_DUPLICATE' })
        expect(await asEditor('PATCH', '/admin/tags/2', { tag: 'RUST' })).toMatchObject({ status: 409, code: 'BLOG_TAG_DUPLICATE' })
        await sql`UPDATE categories SET category = '개발' WHERE categoryId = 2`
        for (const json of [{ isHide: true }, { category: '개발', isHide: false }])
            expect((await asEditor('PATCH', '/admin/categories/2', json)).status).toBe(200)
    })
})

describe('만들기', () => {
    const { asEditor } = createBlogClient(useHub())

    test.each([
        ['/tags', 'tag', 'rust', 1],
        ['/categories', 'category', '개발', 1],
    ] as const)('앞뒤 공백을 지운다: %s', async (path, field, known, id) => {
        const create = async (name: string) => asEditor<Record<string, unknown>>('POST', path, { [field]: name })
        const existing = await create(`  ${known}\n`)
        expect([existing.status, existing.data[field], Object.values(existing.data)[0]]).toEqual([200, known, id])
        const created = await create('　새 것 ')
        expect(created.data[field]).toBe('새 것')
        expect((await create('새 것')).data).toEqual(created.data)
        expect(await create('   ')).toMatchObject({ status: 400, fields: [{ path: field, reason: 'too_short', limit: 1 }] })
    })
})

describe('태그 삭제', () => {
    const getHub = useHub()
    const { asEditor } = createBlogClient(getHub)

    test('글에서 빠진 수를 주고 연결도 지운다', async () => {
        expect(await asEditor('DELETE', '/admin/tags/3')).toMatchObject({ status: 200, data: { tagId: 3, removedFromPosts: 2 } })
        const links: unknown[] = await getHub().sql`SELECT 1 FROM post_tags WHERE tagId = 3`
        expect(links).toEqual([])
        expect(await asEditor('DELETE', '/admin/tags/4')).toMatchObject({ status: 200, data: { tagId: 4, removedFromPosts: 0 } })
        expect(await asEditor('DELETE', '/admin/tags/3')).toMatchObject({ status: 404, code: 'NOT_FOUND' })
    })

    test('작업본에 지운 태그가 남아 있어도 저장하고 발행한다', async () => {
        const editor = await asEditor<{ draft: Content; revision: string }>('GET', '/admin/posts/2')
        expect(editor.data.draft.tagIds).toEqual([2, 3])
        const content = { ...CONTENT, ...FLAGS, tagIds: editor.data.draft.tagIds }
        const saved = await asEditor<{ revision: string }>('PUT', '/posts/2/draft', { ...content, revision: editor.data.revision })
        expect(saved.status).toBe(200)
        expect((await asEditor('POST', '/posts/2/publish', { content, revision: saved.data.revision })).status).toBe(200)
        const links = await getHub().sql`SELECT tagId FROM post_tags WHERE postId = 2`
        expect(links.map(({ tagId }: { tagId: number }) => tagId)).toEqual([2])
    })
})

describe('카테고리 삭제', () => {
    const getHub = useHub()
    const { asEditor } = createBlogClient(getHub)
    const readPost = async (id: number) => {
        const [post] = await getHub().sql`SELECT categoryId, revision, updated_at FROM posts WHERE postId = ${id}`
        return post as { categoryId: number | null; revision: number; updated_at: Date }
    }
    const readDraft = async (id: number) => {
        const [draft] = await getHub().sql`SELECT category_id FROM post_drafts WHERE post_id = ${id}`
        return (draft as { category_id: number | null }).category_id
    }

    test('옮길 곳이 틀리면 아무것도 바꾸지 않는다', async () => {
        const before = await getHub().readTables()
        expect(await asEditor('DELETE', '/admin/categories/2')).toMatchObject({ status: 409, code: 'BLOG_CATEGORY_HAS_POSTS' })
        expect(await asEditor('DELETE', '/admin/categories/2?moveTo=999')).toMatchObject({ status: 404, code: 'BLOG_CATEGORY_NOT_FOUND' })
        expect(await asEditor('DELETE', '/admin/categories/999')).toMatchObject({ status: 404, code: 'BLOG_CATEGORY_NOT_FOUND' })
        expect(await asEditor('DELETE', '/admin/categories/999?moveTo=1')).toMatchObject({ status: 404, code: 'BLOG_CATEGORY_NOT_FOUND' })
        expect(await asEditor('DELETE', '/admin/categories/2?moveTo=2')).toMatchObject({
            status: 400,
            fields: [{ path: 'moveTo', reason: 'invalid_value' }],
        })
        expect(await asEditor('DELETE', '/admin/categories/2?moveTo=일상')).toMatchObject({
            status: 400,
            fields: [{ path: 'moveTo', reason: 'invalid_format' }],
        })
        expect(await getHub().readTables()).toEqual(before)
    })

    test('글과 작업본을 옮긴 뒤에 지운다', async () => {
        const before = await readPost(6)
        expect(await readDraft(2)).toBe(2)
        expect(await asEditor('DELETE', '/admin/categories/2?moveTo=1')).toMatchObject({ status: 200, data: { categoryId: 2 } })
        expect(await readPost(6)).toEqual({ ...before, categoryId: 1 })
        expect([(await readPost(3)).categoryId, (await readPost(5)).categoryId, await readDraft(2)]).toEqual([1, 1, 1])
        expect((await asEditor('DELETE', '/admin/categories/2?moveTo=1')).status).toBe(404)
    })

    test('열어 둔 편집기가 지운 카테고리로 저장하면 없는 카테고리라고 한다', async () => {
        const { data } = await asEditor<{ revision: string }>('GET', '/admin/posts/6')
        const save = async (categoryId: number) => asEditor('PUT', '/posts/6/draft', { ...CONTENT, ...FLAGS, categoryId, revision: data.revision })
        expect(await save(2)).toMatchObject({ status: 404, code: 'BLOG_CATEGORY_NOT_FOUND' })
        expect((await save(1)).status).toBe(200)
    })

    test('작업본만 쓰는 카테고리도 옮겨야 지운다', async () => {
        const { sql } = getHub()
        await sql`INSERT INTO categories (categoryId, category) VALUES (50, '작업본만')`
        await sql`UPDATE post_drafts SET category_id = 50 WHERE post_id = 2`
        expect(await asEditor('DELETE', '/admin/categories/50')).toMatchObject({ status: 409, code: 'BLOG_CATEGORY_HAS_POSTS' })
        expect(await readDraft(2)).toBe(50)
        expect((await asEditor('DELETE', '/admin/categories/50?moveTo=3')).status).toBe(200)
        expect(await readDraft(2)).toBe(3)
    })

    test('지우는 동안 작업본이 들어오면 기다렸다가 거절한다', async () => {
        const { sql } = getHub()
        await sql`INSERT INTO categories (categoryId, category) VALUES (51, '곧 쓸 것')`
        const { answer } = await sql.begin(async (other) => {
            await other`UPDATE post_drafts SET category_id = 51 WHERE post_id = 2`
            const answer = asEditor('DELETE', '/admin/categories/51')
            await waitForLocks(getHub())
            return { answer }
        })
        expect(await answer).toMatchObject({ status: 409, code: 'BLOG_CATEGORY_HAS_POSTS' })
        expect(await readDraft(2)).toBe(51)
    })

    test('쓰지 않는 카테고리는 바로 지운다', async () => {
        await getHub().sql`INSERT INTO categories (categoryId, category) VALUES (52, '빈 것')`
        expect((await asEditor('DELETE', '/admin/categories/52')).status).toBe(200)
        expect((await asEditor('DELETE', '/admin/categories/52')).status).toBe(404)
    })
})

describe('저장과 삭제가 겹칠 때', () => {
    const getHub = useHub()
    const { asEditor } = createBlogClient(getHub)
    /** Published posts, which keep what is saved in a draft, and one that is changed itself. */
    const POSTS = [1, 2, 6, 5]
    const save = async (postId: number, content: Partial<Content>) =>
        asEditor('PUT', `/posts/${postId}/draft`, { ...CONTENT, ...FLAGS, ...content, revision: '0', force: true })
    const ROUNDS = 25

    test('카테고리는 저장한 글이 있으면 남고, 지운 뒤에는 없는 카테고리라고 한다', async () => {
        const { sql } = getHub()
        const seen = new Set<string>()
        for (let round = 0; round < ROUNDS; round += 1) {
            await sql`INSERT INTO categories (categoryId, category) VALUES (60, '겹침') ON DUPLICATE KEY UPDATE isHide = 0`
            const [removed, ...saved] = await Promise.all([
                asEditor('DELETE', '/admin/categories/60'),
                ...POSTS.map(async (postId) => save(postId, { categoryId: 60 })),
            ])
            seen.add(`삭제 ${removed.status} ${removed.code ?? ''}`)
            for (const { status, code } of saved) seen.add(`저장 ${status} ${code ?? ''}`)
            await Promise.all(POSTS.map(async (postId) => save(postId, { categoryId: 1 })))
        }
        const allowed = ['삭제 200 ', '삭제 409 BLOG_CATEGORY_HAS_POSTS', '저장 200 ', '저장 404 BLOG_CATEGORY_NOT_FOUND']
        expect([...seen].filter((answer) => !allowed.includes(answer))).toEqual([])
    })

    test('글을 옮기면서 지울 때도 같다', async () => {
        const { sql } = getHub()
        const statuses: number[] = []
        for (let round = 0; round < ROUNDS; round += 1) {
            await sql`INSERT INTO categories (categoryId, category) VALUES (60, '겹침') ON DUPLICATE KEY UPDATE isHide = 0`
            const answers = await Promise.all([
                asEditor('DELETE', '/admin/categories/60?moveTo=1'),
                ...POSTS.map(async (postId) => save(postId, { categoryId: 60 })),
            ])
            expect(answers[0].status).toBe(200)
            statuses.push(...answers.map(({ status }) => status))
        }
        expect(statuses.filter((status) => ![200, 404].includes(status))).toEqual([])
    })

    /** Does what a request does that locks something first and refers to a category or a tag later. */
    const writeDuring = async (first: string, later: string, path: string) => {
        const { sql } = getHub()
        const { answer } = await sql.begin(async (other) => {
            await other.unsafe(first)
            const answer = asEditor<Record<string, unknown>>('DELETE', path)
            await waitForLocks(getHub())
            await other.unsafe(later)
            return { answer }
        })
        return answer
    }
    const LOCK_POST = 'SELECT postId FROM posts WHERE postId = 1 FOR UPDATE'
    const ADD_POST = `INSERT INTO posts (postId, title, description, categoryId, created_at, updated_at) VALUES (900, '새 글', '본문', 70, NOW(), NOW())`
    const ADD_OTHER_POST = ADD_POST.replace('900', '901').replace('70', '1')

    test.each([
        ['글을 고치는', LOCK_POST, 'UPDATE posts SET categoryId = 70 WHERE postId = 1'],
        ['작업본을 저장하는', LOCK_POST.replace('1', '2'), 'UPDATE post_drafts SET category_id = 70 WHERE post_id = 2'],
        ['새 글을 쓰는', 'SELECT categoryId FROM categories WHERE categoryId = 70 FOR SHARE', ADD_POST],
    ])('카테고리: %s 요청을 기다렸다가 거절한다', async (_, first, later) => {
        await getHub().sql`INSERT INTO categories (categoryId, category) VALUES (70, '기다림') ON DUPLICATE KEY UPDATE isHide = 0`
        expect(await writeDuring(first, later, '/admin/categories/70')).toMatchObject({ status: 409, code: 'BLOG_CATEGORY_HAS_POSTS' })
        expect((await asEditor('DELETE', '/admin/categories/70?moveTo=1')).status).toBe(200)
    })

    test('기다린 새 글도 옮긴다', async () => {
        const { sql } = getHub()
        await sql`DELETE FROM posts WHERE postId = 900`
        await sql`INSERT INTO categories (categoryId, category) VALUES (70, '기다림')`
        const first = 'SELECT categoryId FROM categories WHERE categoryId = 70 FOR SHARE'
        expect((await writeDuring(first, ADD_POST, '/admin/categories/70?moveTo=3')).status).toBe(200)
        expect([...(await sql`SELECT categoryId FROM posts WHERE postId = 900`)]).toEqual([{ categoryId: 3 }])
    })

    test.each([
        ['글을 고치는', LOCK_POST, 1],
        ['새 글을 쓰는', ADD_OTHER_POST, 901],
    ])('태그: %s 요청을 기다렸다가 그 글에서도 뺀다', async (_, first, postId) => {
        await getHub().sql`INSERT INTO tags (tagId, tag) VALUES (70, '기다림')`
        const answer = await writeDuring(first, `INSERT INTO post_tags (postId, tagId) VALUES (${postId}, 70)`, '/admin/tags/70')
        expect(answer).toMatchObject({ status: 200, data: { tagId: 70, removedFromPosts: 1 } })
    })
})
