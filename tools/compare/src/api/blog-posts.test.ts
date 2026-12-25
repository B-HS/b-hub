import { describe, expect, test } from 'bun:test'
import type { Visitor } from '../roles'
import { BLOG_ORIGIN, CONSOLE_ORIGIN } from './request'
import { useHub, type Hub } from './server'

const POSTS = '/api/blog/posts'
const ADMIN_POSTS = '/api/blog/admin/posts'
const SEARCH_LIMIT = 30
/** Views are written after the answer, so a wrong one may show up a little later. */
const SETTLE_MS = 100
const STORED_IMAGE = 'https://blogimg.gumyo.net/11111111-1111-4111-8111-111111111111.webp'
const CONTENT = { title: '제목', description: '본문', categoryId: 1, tagIds: [1], isNotice: false, isHide: false, isComment: true }

type Post = {
    postId: number
    title: string
    excerpt: string
    description?: string
    revision?: string
    match?: { in: string; excerpt: string }
}
type List = { data: Post[]; pagination: { total: number } }
type Facets = {
    scopeTotal: number
    categories: { categoryId: number; category: string; isHide: boolean; count: number }[]
    tags: { tagId: number; tag: string; count: number }[]
}
type Failure = { error: { code: string; fields?: { path: string; reason: string; limit?: number }[] } }
type Written = { postId: number; status: string; publishedAt: string | null; revision: string }

const identify = (visitor: Visitor) => (visitor === 'nobody' ? {} : { actor: visitor })

/** What tests ask the blog for. */
const createBlog = (getHub: () => Hub) => {
    const list = async (query: string, visitor: Visitor = 'nobody') => {
        const { status, json } = await getHub().request(`${POSTS}?${query}`, identify(visitor))
        expect(status).toBe(200)
        return json as List
    }
    const findIds = async (query: string, visitor: Visitor = 'nobody') => (await list(query, visitor)).data.map(({ postId }) => postId)
    const readFacets = async (query: string, visitor: Visitor = 'nobody') => {
        const { status, json } = await getHub().request(`${POSTS}/facets?${query}`, identify(visitor))
        expect(status).toBe(200)
        return (json as { data: Facets }).data
    }
    const addPost = async (
        id: number,
        { title = '글', description = '본문', categoryId = 1, tagIds = [] as number[], publishedAt = '2026-03-01' } = {},
    ) => {
        const { sql } = getHub()
        await sql`
            INSERT INTO posts (postId, categoryId, title, description, created_at, updated_at, published_at, isPublished)
            VALUES (${id}, ${categoryId}, ${title}, ${description}, ${publishedAt}, ${publishedAt}, ${publishedAt}, 1)`
        for (const tagId of tagIds) await sql`INSERT INTO post_tags (postId, tagId) VALUES (${id}, ${tagId})`
    }
    const readViews = async (id: number) => {
        const [row]: { views: number }[] = await getHub().sql`SELECT views FROM posts WHERE postId = ${id}`
        return row?.views ?? Number.NaN
    }
    return { list, findIds, readFacets, addPost, readViews }
}

const readFields = (json: unknown) => (json as Failure).error.fields

describe('글 목록의 정렬과 revision', () => {
    const getHub = useHub()
    const { list, findIds } = createBlog(getHub)

    test('순서를 정하지 않으면 전과 같다', async () => {
        expect(await findIds('')).toEqual([7, 6, 2, 1])
        expect(await findIds('order=asc')).toEqual([7, 6, 2, 1])
        expect(await findIds('sort=publishedAt')).toEqual([7, 6, 2, 1])
    })

    test('정한 순서를 따르고, 값이 같으면 id 로 정한다', async () => {
        expect(await findIds('sort=publishedAt&order=asc')).toEqual([1, 2, 6, 7])
        expect(await findIds('sort=createdAt')).toEqual([7, 6, 2, 1])
        expect(await findIds('sort=updatedAt&order=asc')).toEqual([1, 2, 6, 7])
        expect(await findIds('sort=views')).toEqual([2, 1, 6, 7])
        expect(await findIds('status=all&sort=views&order=asc', 'editor')).toEqual([3, 4, 5, 7, 6, 1, 2])
        expect(await findIds('status=all&sort=views&limit=2&page=2', 'editor')).toEqual([6, 7])
    })

    test('초안을 만든 날짜로 정렬한다', async () => {
        await getHub().sql`
            INSERT INTO posts (postId, title, description, created_at, updated_at)
            VALUES (20, '먼저', '', '2026-01-01', '2026-04-01'), (21, '나중', '', '2026-03-01', '2026-03-01')`
        expect(await findIds('status=draft', 'admin')).toEqual([20, 21, 4])
        expect(await findIds('status=draft&sort=createdAt', 'admin')).toEqual([21, 4, 20])
        expect(await findIds('status=draft&sort=createdAt&order=asc', 'admin')).toEqual([20, 4, 21])
    })

    test('모르는 정렬은 거절한다', async () => {
        for (const [query, path] of [
            ['sort=title', 'sort'],
            ['sort=postId;DROP', 'sort'],
            ['sort=views&order=up', 'order'],
        ] as const) {
            const { status, json } = await getHub().request(`${POSTS}?${query}`)
            expect([status, readFields(json)]).toEqual([400, [{ path, reason: 'invalid_value' }]])
        }
    })

    test('상태와 숨김을 함께 적용한다', async () => {
        expect(await findIds('status=all&isHide=true', 'admin')).toEqual([3])
        expect(await findIds('status=hidden&isHide=true', 'admin')).toEqual([3])
        expect(await findIds('status=published&isHide=true', 'admin')).toEqual([])
        expect(await findIds('isHide=true', 'admin')).toEqual([3])
        expect(await findIds('status=all&isHide=true')).toEqual([7, 6, 2, 1])
    })

    test('revision 은 글을 볼 권한이 있는 사람에게만 준다', async () => {
        for (const visitor of ['nobody', 'expired', 'user', 'operator'] as const)
            for (const post of (await list('', visitor)).data) expect(post).not.toHaveProperty('revision')
        for (const visitor of ['admin', 'editor'] as const)
            expect((await list('sort=publishedAt', visitor)).data.map(({ postId, revision }) => [postId, revision])).toEqual([
                [5, '1.0'],
                [7, '0.0'],
                [3, '1.0'],
                [6, '0.1'],
                [2, '2.3'],
                [1, '1.0'],
                [21, '0.0'],
                [20, '0.0'],
                [4, '0.0'],
            ])
        const elsewhere = await getHub().request(`${POSTS}?status=all`, { actor: 'admin', origin: 'https://mail.gumyo.net' })
        expect((elsewhere.json as List).data.map(({ postId, revision }) => [postId, revision])).toEqual([7, 6, 2, 1].map((id) => [id, undefined]))
    })

    test('목록의 revision 으로 저장하고, 옛 것이면 409 다', async () => {
        const revision = (await list('status=revising', 'editor')).data.find(({ postId }) => postId === 2)?.revision
        const editor = await getHub().request(`${ADMIN_POSTS}/2`, { actor: 'editor' })
        expect((editor.json as { data: { revision: string } }).data.revision).toBe(revision ?? '')
        const save = () =>
            getHub().request(`${POSTS}/2/draft`, { method: 'PUT', actor: 'editor', origin: BLOG_ORIGIN, json: { ...CONTENT, revision } })
        expect((await save()).status).toBe(200)
        const refused = await save()
        expect([refused.status, (refused.json as Failure).error.code]).toEqual([409, 'BLOG_POST_CONFLICT'])
    })
})

describe('편집기용 글', () => {
    const getHub = useHub()
    const read = async (id: number) => {
        const { status, json } = await getHub().request(`${ADMIN_POSTS}/${id}`, { actor: 'editor', origin: CONSOLE_ORIGIN })
        expect(status).toBe(200)
        return (json as { data: { draft: Record<string, unknown> | null; revision: string } }).data
    }

    test('작업본의 카테고리와 태그의 이름을 준다', async () => {
        const { draft, revision } = await read(2)
        expect(revision).toBe('2.3')
        expect(draft).toEqual({
            title: '공지 수정안',
            description: '공지 수정 본문',
            categoryId: 2,
            categoryName: '일상',
            tagIds: [2, 3],
            tags: [
                { tagId: 2, tag: '타입스크립트' },
                { tagId: 3, tag: '초안 전용' },
            ],
            images: [],
            readingMinutes: 1,
            isNotice: true,
            isHide: false,
            isComment: true,
            savedAt: '2026-02-08T00:00:00.000Z',
            revision: 3,
            baseRevision: 1,
            isStale: true,
        })
    })

    test('비어 있는 작업본과 없는 작업본', async () => {
        expect((await read(6)).draft).toMatchObject({ categoryId: null, categoryName: null, tagIds: [], tags: [], images: [], readingMinutes: 1 })
        expect((await read(1)).draft).toBeNull()
    })

    test('새로 넣은 그림의 크기, 숨긴 카테고리, 읽는 시간', async () => {
        const description = `![새 그림](${STORED_IMAGE})\n\n${'가'.repeat(1001)}`
        const json = { ...CONTENT, description, categoryId: 3, tagIds: [3, 1], revision: '', force: true }
        const saved = await getHub().request(`${POSTS}/1/draft`, { method: 'PUT', actor: 'editor', origin: BLOG_ORIGIN, json })
        expect(saved.status).toBe(200)
        expect((await read(1)).draft).toMatchObject({
            categoryName: '숨김',
            tagIds: [3, 1],
            tags: [{ tagId: 1 }, { tagId: 3 }],
            images: [{ url: STORED_IMAGE, width: 640, height: 480 }],
            readingMinutes: 3,
        })
    })

    test('지운 태그의 이름은 빠진다', async () => {
        await getHub().sql`DELETE FROM post_tags WHERE tagId = 3`
        await getHub().sql`DELETE FROM tags WHERE tagId = 3`
        expect((await read(2)).draft).toMatchObject({ tagIds: [2, 3], tags: [{ tagId: 2, tag: '타입스크립트' }] })
    })
})

describe('조건별 글 수', () => {
    const getHub = useHub()
    const { list, readFacets, addPost } = createBlog(getHub)
    const countPosts = async (query: URLSearchParams, visitor: Visitor) => (await list(query.toString(), visitor)).pagination.total

    /** Asks the list for the number of posts behind each choice. */
    const countChoices = async (query: string, { categories, tags }: Facets, visitor: Visitor) => {
        const change = (name: string, value: string) => {
            const changed = new URLSearchParams(query)
            changed.set(name, value)
            return changed
        }
        const filter = new URLSearchParams(query)
        const chosen = filter.get('tagMatch') === 'all' ? (filter.get('tagIds') ?? '') : ''
        const scope = new URLSearchParams(filter.has('status') ? { status: filter.get('status') ?? '' } : {})
        return {
            scopeTotal: await countPosts(scope, visitor),
            categories: await Promise.all(categories.map(({ categoryId }) => countPosts(change('categoryId', `${categoryId}`), visitor))),
            tags: await Promise.all(tags.map(({ tagId }) => countPosts(change('tagIds', `${chosen},${tagId}`), visitor))),
        }
    }

    test.each([
        ['', 'nobody'],
        ['page=3&limit=1&view=summary', 'nobody'],
        ['categoryId=1', 'nobody'],
        ['categoryId=99', 'nobody'],
        ['keyword=본문', 'nobody'],
        ['keyword=없는 말', 'nobody'],
        ['isNotice=false', 'nobody'],
        ['tagIds=1', 'nobody'],
        ['tagIds=1,2&categoryId=2', 'nobody'],
        ['tagIds=1&tagMatch=all', 'nobody'],
        ['tagIds=2,3&tagMatch=all&categoryId=1&keyword=글', 'nobody'],
        ['status=draft', 'nobody'],
        ['status=draft', 'user'],
        ['', 'admin'],
        ['status=all&tagIds=3&tagMatch=all', 'admin'],
        ['status=draft&keyword=초안', 'editor'],
        ['status=scheduled', 'editor'],
        ['status=hidden&categoryId=2', 'editor'],
        ['status=revising&isHide=false', 'editor'],
    ] as const)('목록의 전체 수와 같다: %s, %s', async (query, visitor) => {
        const facets = await readFacets(query, visitor)
        const counts = {
            scopeTotal: facets.scopeTotal,
            categories: facets.categories.map(({ count }) => count),
            tags: facets.tags.map(({ count }) => count),
        }
        expect(counts).toEqual(await countChoices(query, facets, visitor))
    })

    test('고른 것은 자기 종류의 수를 줄이지 않는다', async () => {
        const facets = await readFacets('categoryId=1&tagIds=1')
        expect(facets).toEqual({
            scopeTotal: 4,
            categories: [
                { categoryId: 1, category: '개발', isHide: false, count: 3 },
                { categoryId: 2, category: '일상', isHide: false, count: 0 },
            ],
            tags: [
                { tagId: 1, tag: 'rust', count: 3 },
                { tagId: 2, tag: '타입스크립트', count: 1 },
                { tagId: 3, tag: '초안 전용', count: 0 },
            ],
        })
    })

    test('초안에만 있는 태그와 숨긴 카테고리는 권한이 있는 사람에게만 보인다', async () => {
        await getHub().sql`DELETE FROM post_tags WHERE postId = 6 AND tagId = 3`
        const names = ({ categories, tags }: Facets) => [categories.map(({ category }) => category), tags.map(({ tag }) => tag)]
        const open = [
            ['개발', '일상'],
            ['rust', '타입스크립트'],
        ]
        for (const visitor of ['nobody', 'user', 'operator'] as const) expect(names(await readFacets('status=draft', visitor))).toEqual(open)
        const elsewhere = await getHub().request(`${POSTS}/facets?status=draft`, { actor: 'admin', origin: 'https://mail.gumyo.net' })
        expect(names((elsewhere.json as { data: Facets }).data)).toEqual(open)
        expect(names(await readFacets('status=draft', 'editor'))).toEqual([['개발', '일상', '숨김'], ['초안 전용']])
    })

    test('태그를 10개까지 고를 수 있다', async () => {
        const tagIds = Array.from({ length: 11 }, (_, index) => 100 + index)
        for (const tagId of tagIds) await getHub().sql`INSERT INTO tags (tagId, tag) VALUES (${tagId}, ${`태그 ${tagId}`})`
        await addPost(30, { tagIds })
        await addPost(31, { tagIds: tagIds.slice(0, 10) })
        const chosen = tagIds.slice(0, 10).join(',')
        const count = async (query: string) => (await readFacets(query)).tags.filter(({ tagId }) => tagId >= 100).map(({ count }) => count)
        expect(await count(`tagIds=${chosen}&tagMatch=all`)).toEqual([...Array<number>(10).fill(2), 1])
        expect(await count(`tagIds=${chosen}&tagMatch=any`)).toEqual([...Array<number>(10).fill(2), 1])
        expect((await list(`tagIds=${chosen}&tagId=110&tagMatch=all`)).pagination.total).toBe(1)
        const refused = await getHub().request(`${POSTS}/facets?tagIds=${tagIds.join(',')}`)
        expect([refused.status, readFields(refused.json)]).toEqual([400, [{ path: 'tagIds', reason: 'too_long', limit: 10 }]])
    })

    test('검색 한도를 목록과 따로 센다', async () => {
        const search = async (path: string, address: string, visitor: Visitor = 'nobody') => {
            const headers = { 'x-forwarded-for': address }
            return (await getHub().request(`${path}?keyword=rust`, { headers, ...identify(visitor) })).status
        }
        const [guest, neighbor] = ['203.0.113.60', '203.0.113.61']
        for (const path of [POSTS, `${POSTS}/facets`]) {
            const answers = await Promise.all(Array.from({ length: SEARCH_LIMIT }, () => search(path, guest)))
            expect(answers.filter((status) => status !== 200)).toEqual([])
        }
        for (const path of [POSTS, `${POSTS}/facets`]) {
            expect(await search(path, guest)).toBe(429)
            expect(await search(path, neighbor)).toBe(200)
            expect(await search(path, guest, 'editor')).toBe(200)
        }
        const browsing = await getHub().request(`${POSTS}/facets`, { headers: { 'x-forwarded-for': guest } })
        expect(browsing.status).toBe(200)
    })

    test('공개 글이 하나도 없어도 된다', async () => {
        await getHub().sql`UPDATE posts SET isHide = 1`
        const { scopeTotal, categories, tags } = await readFacets('keyword=글')
        expect([scopeTotal, categories.map(({ count }) => count), tags]).toEqual([0, [0, 0], []])
    })
})

describe('관련 글', () => {
    const getHub = useHub()
    const { addPost, readViews } = createBlog(getHub)
    const read = async (id: number | string, query = '', visitor: Visitor = 'nobody') => {
        const { status, json } = await getHub().request(`${POSTS}/${id}/related?${query}`, identify(visitor))
        return { status, json, posts: (json as { data?: { posts: Post[] } }).data?.posts ?? [] }
    }
    const findRelated = async (id: number, query?: string, visitor: Visitor = 'nobody') =>
        (await read(id, query, visitor)).posts.map(({ postId }) => postId)

    test('같은 태그의 수, 같은 카테고리, 발행 시각 순이다', async () => {
        expect(await findRelated(1)).toEqual([7, 2, 6])
        await addPost(40, { categoryId: 2, tagIds: [1, 2], publishedAt: '2025-01-01' })
        await addPost(41, { categoryId: 1, publishedAt: '2025-01-02' })
        await addPost(42, { categoryId: 2, publishedAt: '2026-03-02' })
        expect(await findRelated(1, 'limit=10')).toEqual([40, 7, 2, 6, 41, 42])
        expect(await findRelated(1)).toEqual([40, 7, 2, 6])
        expect(await findRelated(1, 'limit=1')).toEqual([40])
    })

    test('태그가 없는 글에도 나온다', async () => {
        expect(await findRelated(41, 'limit=10')).toEqual([7, 2, 1, 42, 6, 40])
    })

    test('본문을 뺀 요약만 주고 조회수를 올리지 않는다', async () => {
        const before = await readViews(1)
        const { posts } = await read(1, '', 'admin')
        expect(posts.length).toBe(4)
        for (const post of posts) {
            expect(post).toHaveProperty('excerpt')
            for (const field of ['description', 'revision', 'match']) expect(post).not.toHaveProperty(field)
        }
        await Bun.sleep(SETTLE_MS)
        expect(await readViews(1)).toBe(before)
    })

    test('공개가 아닌 글은 방문자에게 404 이고, 볼 수 있는 사람에게도 공개한 글만 권한다', async () => {
        for (const id of [3, 4, 5, 999])
            for (const visitor of ['nobody', 'user', 'operator'] as const) {
                const { status, json } = await read(id, '', visitor)
                expect([status, (json as Failure).error.code]).toEqual([404, 'BLOG_POST_NOT_FOUND'])
            }
        expect(await findRelated(4, 'limit=10', 'editor')).toEqual([6, 42, 7, 2, 1, 41, 40])
        expect((await read(999, '', 'editor')).status).toBe(404)
    })

    test('개수의 범위', async () => {
        for (const limit of ['0', '11', 'many', '']) expect((await read(1, `limit=${limit}`)).status).toBe(400)
        expect((await read('abc')).status).toBe(400)
    })

    test('공개 글이 모자라면 있는 만큼만 준다', async () => {
        await getHub().sql`UPDATE posts SET isHide = 1 WHERE postId NOT IN (1, 7)`
        expect(await findRelated(1)).toEqual([7])
        await getHub().sql`UPDATE posts SET isHide = 1 WHERE postId = 7`
        expect(await findRelated(1)).toEqual([])
    })
})

describe('검색어가 있는 위치', () => {
    const getHub = useHub()
    const { list, addPost } = createBlog(getHub)
    const filler = '채우는 말 '.repeat(60)
    const search = async (keyword: string, query = '') => (await list(`keyword=${encodeURIComponent(keyword)}${query}`)).data
    const findOne = async (keyword: string) => {
        const [post, ...rest] = await search(keyword)
        if (!post?.match || rest.length > 0) throw new Error(`${keyword}: 글이 하나가 아니거나 위치가 없다`)
        return { excerpt: post.excerpt, match: post.match }
    }

    test('검색어가 있을 때만 준다', async () => {
        for (const query of ['', 'keyword=%20', 'categoryId=1']) for (const post of (await list(query)).data) expect(post).not.toHaveProperty('match')
        for (const post of await search('글')) expect(post).toHaveProperty('match')
    })

    test('제목, 본문, 태그 순서로 하나만 알린다', async () => {
        await getHub().sql`INSERT INTO tags (tagId, tag) VALUES (50, 'Wasm')`
        await addPost(50, { title: 'WASM 이야기', description: `${filler}wasm 과 rust`, tagIds: [50] })
        await addPost(51, { title: '다른 이야기', description: `${filler}**Wasm** 과 rust`, tagIds: [50] })
        await addPost(52, { title: '또 다른 이야기', description: filler, tagIds: [50] })
        const found = await search('wasm', '&view=summary&sort=createdAt&order=asc')
        expect(found.map(({ postId, match }) => [postId, match?.in])).toEqual([
            [50, 'title'],
            [51, 'body'],
            [52, 'tag'],
        ])
        const [inTitle, inBody, inTag] = found
        expect(inTitle?.match?.excerpt).toEndWith(' wasm 과 rust')
        expect(inBody?.match?.excerpt).toEndWith(' Wasm 과 rust')
        expect(inBody?.match?.excerpt).toStartWith('…')
        expect(inBody?.excerpt).not.toContain('Wasm')
        expect(inTag?.match?.excerpt).toBe(inTag?.excerpt ?? '')
    })

    test('본문 뒤쪽과 코드 블록의 앞뒤를 보여 준다', async () => {
        await addPost(53, { description: `${filler}\n\n## 앞 문장 Needle 뒤 문장\n\n${filler}\n\`\`\`ts\nconst haystack = 'pin'\n\`\`\`` })
        const body = await findOne('NEEDLE')
        expect(body.match.in).toBe('body')
        expect(body.match.excerpt).toContain(' 말 앞 문장 Needle 뒤 문장 채우는 말 ')
        expect(body.match.excerpt).toStartWith('…')
        expect(body.match.excerpt).toEndWith('…')
        expect((await findOne('HayStack')).match).toEqual({ in: 'body', excerpt: "const haystack = 'pin'" })
    })

    test('표시 속에 있거나 데이터베이스만 같다고 보는 말이면 지금의 요약을 준다', async () => {
        await addPost(54, { title: 'Résumé', description: `${filler}[링크](https://example.test/only-in-address)` })
        const inTitle = await findOne('resume')
        expect(inTitle.match).toEqual({ in: 'title', excerpt: inTitle.excerpt })
        const inBody = await findOne('only-in-address')
        expect(inBody.match).toEqual({ in: 'body', excerpt: inBody.excerpt })
    })

    test('특수 문자를 글자로 찾는다', async () => {
        await addPost(55, { description: '앞 a.b(c) 뒤' })
        await addPost(56, { description: '앞 aXb(c) 뒤' })
        expect((await findOne('A.B(C)')).match).toEqual({ in: 'body', excerpt: '앞 a.b(c) 뒤' })
    })

    test('이모지 가운데에서 잘리면 그 글자를 통째로 뺀다', async () => {
        const [family, flag, thumb] = ['👨‍👩‍👧', '🇰🇷', '👍🏽']
        const fill = (character: string, count: number) => character.repeat(count)
        const cases = [
            [`찾기 ${fill('가', 196)}${family}`, `찾기 ${fill('가', 196)}…`],
            [`찾기 ${fill('가', 196)}${flag}`, `찾기 ${fill('가', 196)}…`],
            [`찾기 ${fill('가', 196)}${thumb}`, `찾기 ${fill('가', 196)}…`],
            [`${fill('가', 300)}${family}${fill('나', 57)}찾기${fill('다', 300)}`, `…${fill('나', 57)}찾기${fill('다', 141)}…`],
            [`${fill('가', 300)}${flag}${fill('나', 59)}찾기${fill('다', 300)}`, `…${fill('나', 59)}찾기${fill('다', 139)}…`],
            [`${fill(flag, 100)}나찾기${fill(flag, 200)}`, `…${fill(flag, 29)}나찾기${fill(flag, 69)}…`],
            [`${fill(family, 100)}나찾기${fill(thumb, 200)}`, `…${fill(family, 11)}나찾기${fill(thumb, 71)}…`],
        ] as const
        for (const [index, [description]] of cases.entries()) await addPost(60 + index, { description })
        const found = await search('찾기', '&view=summary&sort=createdAt&order=asc')
        expect(found.map(({ match }) => match?.excerpt)).toEqual(cases.map(([, excerpt]) => excerpt))
    })
})

describe('조회수', () => {
    const getHub = useHub()
    const { readViews } = createBlog(getHub)
    const visit = async (id: number | string, address: string, visitor: Visitor = 'nobody') =>
        getHub().request(`${POSTS}/${id}/view`, { method: 'POST', headers: { 'x-forwarded-for': address }, ...identify(visitor) })
    const open = async (id: number, query = '', visitor: Visitor = 'nobody') => getHub().request(`${POSTS}/${id}${query}`, identify(visitor))
    const expectViews = async (id: number, views: number) => {
        await getHub().waitFor(async () => ((await readViews(id)) >= views ? true : undefined))
        await Bun.sleep(SETTLE_MS)
        expect(await readViews(id)).toBe(views)
    }

    test('같은 방문자는 한 번만, 다른 방문자는 따로 센다', async () => {
        const answer = await visit(1, '203.0.113.70')
        expect([answer.status, answer.text]).toEqual([204, ''])
        await expectViews(1, 11)
        expect((await visit(1, '203.0.113.70')).status).toBe(204)
        expect((await visit(1, '203.0.113.70', 'admin')).status).toBe(204)
        await expectViews(1, 11)
        await visit(1, '203.0.113.71')
        await expectViews(1, 12)
        await visit(2, '203.0.113.70', 'admin')
        await expectViews(2, 21)
    })

    test('동시에 여러 번 보내도 한 번만 센다', async () => {
        const answers = await Promise.all(Array.from({ length: 20 }, () => visit(6, '203.0.113.72')))
        expect(answers.filter(({ status }) => status !== 204)).toEqual([])
        await expectViews(6, 4)
    })

    test('공개가 아닌 글은 관리자에게도 404 이고 세지 않는다', async () => {
        for (const id of [3, 4, 5, 999])
            for (const visitor of ['nobody', 'admin'] as const) {
                const { status, json } = await visit(id, '203.0.113.73', visitor)
                expect([status, (json as Failure).error.code]).toEqual([404, 'BLOG_POST_NOT_FOUND'])
            }
        expect((await visit('abc', '203.0.113.73')).status).toBe(400)
        await Bun.sleep(SETTLE_MS)
        for (const id of [3, 4, 5]) expect(await readViews(id)).toBe(0)
    })

    test('거절당한 방문은 공개한 뒤의 방문을 막지 않는다', async () => {
        await getHub().sql`UPDATE posts SET isHide = 0 WHERE postId = 3`
        expect((await visit(3, '203.0.113.73')).status).toBe(204)
        await expectViews(3, 1)
    })

    test('글 조회는 전처럼 매번 세고, 앱이 따로 알리면 세지 않는다', async () => {
        await open(7)
        await expectViews(7, 1)
        await open(7, '?track=true', 'admin')
        await expectViews(7, 2)
        for (const visitor of ['nobody', 'admin'] as const) expect((await open(7, '?track=false', visitor)).status).toBe(200)
        await visit(7, '203.0.113.74')
        await expectViews(7, 3)
        expect((await open(7, '?track=no')).status).toBe(400)
        expect((await open(4, '?track=false')).status).toBe(404)
    })
})

describe('같은 글을 두 번 만들지 않기', () => {
    const getHub = useHub()
    const create = async (json: Record<string, unknown>) => {
        const response = await getHub().request(POSTS, { method: 'POST', actor: 'editor', origin: BLOG_ORIGIN, json })
        return { status: response.status, json: response.json, post: (response.json as { data?: Written }).data }
    }
    const countAll = async () => {
        const [row]: { total: number | string }[] = await getHub().sql`SELECT COUNT(*) AS total FROM posts`
        return Number(row?.total)
    }
    const readTitle = async (id?: number) => {
        const [row]: { title: string }[] = await getHub().sql`SELECT title FROM posts WHERE postId = ${id}`
        return row?.title
    }

    test('다시 온 요청에는 처음 만든 글을 주고 덮어쓰지 않는다', async () => {
        const [createKey, total] = [crypto.randomUUID(), await countAll()]
        const first = await create({ title: '처음', createKey })
        expect([first.status, first.post?.revision, first.post?.status]).toEqual([200, '0.0', 'draft'])
        expect(await create({ title: '두 번째', tagIds: [1], createKey: createKey.toUpperCase() })).toEqual(first)
        expect(await countAll()).toBe(total + 1)
        expect(await readTitle(first.post?.postId)).toBe('처음')
        const [tags]: { total: number | string }[] = await getHub().sql`SELECT COUNT(*) AS total FROM post_tags WHERE postId = ${first.post?.postId}`
        expect(Number(tags?.total)).toBe(0)
    })

    test('그 사이에 바뀐 상태와 revision 을 준다', async () => {
        const createKey = crypto.randomUUID()
        const first = await create({ ...CONTENT, createKey })
        const path = `${POSTS}/${first.post?.postId}`
        const change = async (method: string, action: string, json: unknown) => {
            const { json: answer } = await getHub().request(`${path}/${action}`, { method, actor: 'admin', origin: BLOG_ORIGIN, json })
            return (answer as { data: Written }).data
        }
        const published = await change('POST', 'publish', { content: CONTENT, revision: first.post?.revision })
        expect((await create({ ...CONTENT, createKey })).post).toEqual(published)
        expect(published).toMatchObject({ status: 'published', revision: '1.0' })
        const draft = await change('PUT', 'draft', { ...CONTENT, title: '작업본', revision: published.revision })
        const again = await create({ ...CONTENT, categoryId: 999, isPublished: true, createKey })
        expect(again).toMatchObject({ status: 200, post: { ...published, revision: '1.1' } })
        expect(draft.revision).toBe('1.1')
    })

    test('동시에 보내도 글이 하나다', async () => {
        const [createKey, total] = [crypto.randomUUID(), await countAll()]
        const answers = await Promise.all(Array.from({ length: 5 }, (_, index) => create({ title: `동시 ${index}`, createKey })))
        expect(answers.map(({ status }) => status)).toEqual(Array<number>(5).fill(200))
        expect(new Set(answers.map(({ post }) => post?.postId)).size).toBe(1)
        expect(await countAll()).toBe(total + 1)
    })

    test('찾은 뒤에 다른 요청이 먼저 넣었으면 그 글을 준다', async () => {
        const { sql, waitFor } = getHub()
        const createKey = crypto.randomUUID()
        // The other request has added the post but not finished, so this one does not find it and has to wait when it adds it as well.
        const { answer } = await sql.begin(async (other) => {
            await other`
                INSERT INTO posts (title, description, created_at, updated_at, create_key)
                VALUES ('먼저 온 글', '', NOW(), NOW(), ${createKey})`
            const answer = create({ title: '나중에 온 글', createKey })
            await waitFor(async () => {
                const waiting: unknown[] = await sql`SELECT 1 FROM performance_schema.data_lock_waits`
                return waiting.length > 0 || undefined
            })
            return { answer }
        })
        const { status, post } = await answer
        expect([status, await readTitle(post?.postId)]).toEqual([200, '먼저 온 글'])
    })

    test('만들지 못한 요청은 키를 쓰지 않는다', async () => {
        const createKey = crypto.randomUUID()
        expect((await create({ title: '제목', isPublished: true, createKey })).status).toBe(400)
        expect((await create({ ...CONTENT, categoryId: 999, createKey })).status).toBe(404)
        const created = await create({ ...CONTENT, title: '고친 요청', createKey })
        expect([created.status, await readTitle(created.post?.postId)]).toEqual([200, '고친 요청'])
    })

    test('키가 없으면 보낼 때마다 만들고, uuid 가 아니면 거절한다', async () => {
        const total = await countAll()
        const [first, second] = [await create({}), await create({ createKey: null })]
        expect(first.post?.postId).not.toBe(second.post?.postId)
        for (const createKey of ['', 'first', '12345']) {
            const { status, json } = await create({ createKey })
            expect([status, readFields(json)]).toEqual([400, [{ path: 'createKey', reason: 'invalid_format' }]])
        }
        expect(await countAll()).toBe(total + 2)
    })
})
