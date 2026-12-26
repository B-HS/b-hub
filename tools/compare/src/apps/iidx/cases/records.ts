import type { CompareCase, CompareSuite, RequestSpec } from '../../../types'

/** The songs of the sample data. */
const CHARTS = { first: `chart-${'1'.repeat(32)}`, second: `chart-${'2'.repeat(32)}`, removed: `chart-${'3'.repeat(32)}` }

const createContent = (text: string) => ({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text }] }] })

const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })
const send = (
    name: string,
    method: string,
    path: string,
    json: unknown,
    actor = 'owner',
    extra: Partial<RequestSpec<string>> = {},
): CompareCase<string> => ({
    name,
    request: { method, path, json, actor, ...extra },
})

const readId = (body: string) => {
    const { data }: { data?: { id?: string } } = JSON.parse(body)
    return data?.id ?? ''
}

export const recordSuite: CompareSuite<string> = {
    name: 'records',
    cases: [
        get('곡 목록', '/api/catalog'),
        get('기록 비로그인', '/api/records'),
        get('기록', '/api/records', 'owner'),
        send('기록 바꾸기', 'PATCH', '/api/records', { chartId: CHARTS.first, lamp: 'HARD', scoreGrade: 'AAA', memo: '새 메모' }),
        send('기록 더하기', 'PATCH', '/api/records', { chartId: CHARTS.second, lamp: 'FAILED' }),
        send('없는 곡', 'PATCH', '/api/records', { chartId: CHARTS.removed, lamp: 'FAILED' }),
        send('틀린 램프', 'PATCH', '/api/records', { chartId: CHARTS.first, lamp: 'BEST' }),
        send('다른 사이트의 기록', 'PATCH', '/api/records', { chartId: CHARTS.first, lamp: 'HARD' }, 'owner', {
            headers: { origin: 'https://evil.example.test' },
        }),
        get('바뀐 기록', '/api/records', 'owner'),
        get('게시판', '/api/board/posts'),
        {
            ...send('글쓰기', 'POST', '/api/board/posts', { kind: 'general', title: ' 새 글 ', content: createContent('본문') }),
            save: ({ body }) => ({ post: readId(body) }),
        },
        {
            name: '댓글 쓰기',
            request: ({ post }) => ({ method: 'POST', path: `/api/board/posts/${post}/comments`, json: { content: '첫 댓글' }, actor: 'other' }),
        },
        { name: '새 글', request: ({ post }) => ({ path: `/api/board/posts/${post}`, actor: 'owner' }) },
        { name: '남의 글 지우기', request: ({ post }) => ({ method: 'DELETE', path: `/api/board/posts/${post}`, actor: 'other' }) },
        { name: '글 지우기', request: ({ post }) => ({ method: 'DELETE', path: `/api/board/posts/${post}`, actor: 'owner' }) },
    ],
}
