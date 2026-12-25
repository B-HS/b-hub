import { resolve } from 'node:path'
import { ORIGIN_DIR } from '../config'
import type { CompareCase, CompareSuite, Normalizer, UpstreamFixture } from '../types'

const IMAGE = '/api/badge/image'
const POSTS = '/api/blog/posts'
const PUBLIC_LIMIT = 60
const TOLERANCE = 0.03
const LIMITED_CLIENT = '203.0.113.60'
const COUNTED_FIRST = { status: 400, reason: '요청 한도를 입력 검증보다 먼저 셈' }
const EVERY_WEIGHT = { status: 200, reason: '내장 글꼴의 굵기를 모두 그리고 JetBrains Mono 와 Pretendard 를 더함' }
const ENCRYPTED = { status: 200, reason: 'http 아이콘 주소는 https 로 바꿔 받음' }
const OWN_LIMIT = { status: 200, reason: '배지의 한도는 1분 300회' }
const NUMERIC_ID = { status: 400, reason: '숫자가 아닌 ID 는 400 으로 통일' }
const SVG = '<svg width="24" height="24"><circle cx="12" cy="12" r="10" fill="#e11d48"/></svg>'

const LIMIT: Normalizer = { pattern: /^(?:\d|[1-5]\d|60|2[4-9]\d|300)$/g, label: '(남은 한도)' }
const SHORT_LIVED: Normalizer = { pattern: /^public, max-age=(?:300|31536000, immutable)$/g, label: '(빠진 그림은 300초)' }

const readFont = async (name: string) =>
    new Uint8Array(await Bun.file(resolve(ORIGIN_DIR, 'node_modules/@fontsource/inter/files', name)).arrayBuffer())

const UPSTREAM: UpstreamFixture[] = [
    {
        match: /css2\?family=Known(?:%20|\+)Font/,
        body: "@font-face { src: url('https://fonts.gstatic.com/s/known.woff') format('woff'); }",
        headers: { 'content-type': 'text/css' },
    },
    { match: /css2\?family=/, status: 400, body: 'unknown' },
    { match: /fonts\.gstatic\.com\/s\/known\.woff$/, body: await readFont('inter-latin-700-normal.woff'), headers: { 'content-type': 'font/woff' } },
    { match: /example\.com\/icon\.svg$/, body: SVG, headers: { 'content-type': 'image/svg+xml' } },
    { match: /example\.com\/moved$/, status: 302, body: '', headers: { location: 'https://example.com/icon.svg' } },
    { match: /example\.com\/inside$/, status: 302, body: '', headers: { location: 'https://127.0.0.1/icon.svg' } },
    { match: /example\.com\/page$/, body: '<html></html>', headers: { 'content-type': 'text/html' } },
]

const badge = (name: string, query: Record<string, string>, extra: Partial<CompareCase> = {}): CompareCase => ({
    name: `배지 ${name}`,
    request: { path: `${IMAGE}?${new URLSearchParams(query)}`, headers: { 'x-forwarded-for': `198.51.100.${name.length}` } },
    pictureTolerance: TOLERANCE,
    normalize: [LIMIT],
    additions: ['header etag'],
    ...extra,
})
const incomplete = (name: string, query: Record<string, string>, extra: Partial<CompareCase> = {}) =>
    badge(name, query, { normalize: [LIMIT, SHORT_LIVED], ...extra })
const refused = (name: string, query: Record<string, string>) => badge(name, query, { intended: COUNTED_FIRST })
const cover = (id: string): CompareCase => ({ name: `썸네일 ${id}`, request: { path: `${POSTS}/${id}/thumbnail` }, pictureTolerance: TOLERANCE })

export const imagesSuite: CompareSuite = {
    name: 'images',
    upstream: UPSTREAM,
    cases: [
        { name: '글꼴 목록', request: { path: '/api/badge/fonts' }, intended: EVERY_WEIGHT },
        badge('기본', {}),
        badge('기본 다시', {}),
        badge('아이콘', { icon: 'docker', text: 'Docker', backgroundColor: '#1d63ed', color: 'white' }),
        badge('그림 파일 아이콘', { icon: 'bicon', text: '', width: '200', height: '200', fontSize: '100' }),
        incomplete('없는 아이콘', { icon: '../secret', text: 'x' }),
        badge('한글', { font: 'Noto Sans KR', fontWeight: '700', text: '한글 배지' }),
        badge('긴 글', { text: 'A very long badge text that does not fit in the picture at all', width: '400', height: '80' }),
        badge('테일윈드', { tailwind: 'rounded-full p-4 border-4 border-red-500 bg-yellow-200', text: 'Tail' }),
        badge('스타일', {
            css: JSON.stringify({
                borderRadius: 40,
                padding: '10px 30px',
                justifyContent: 'flex-start',
                border: '6px solid #f00',
                position: 'fixed',
            }),
        }),
        badge('잘못된 스타일', { css: '{oops' }),
        badge('작은 배지', { width: '88', height: '31', text: 'hi', fontSize: '12', iconSize: '16', icon: 'ts' }),
        badge('구글 글꼴', { font: 'Known Font', fontWeight: '700', text: 'Known' }),
        incomplete('없는 글꼴', { font: 'Unknown Font', text: 'Unknown' }, { ignoredRequests: /css\?family=/ }),
        badge('주소 아이콘', { iconUrl: 'https://example.com/icon.svg', text: 'Icon' }),
        badge('옮겨진 주소 아이콘', { iconUrl: 'https://example.com/moved', text: 'Icon' }),
        incomplete('내부로 옮겨진 주소 아이콘', { iconUrl: 'https://example.com/inside', text: 'Icon' }),
        incomplete('그림이 아닌 주소 아이콘', { iconUrl: 'https://example.com/page', text: 'Icon' }),
        incomplete('내부 주소 아이콘', { iconUrl: 'https://192.168.0.1/icon.svg', text: 'Icon' }),
        badge('암호화되지 않은 주소 아이콘', { iconUrl: 'http://example.com/icon.svg', text: 'Icon' }, { intended: ENCRYPTED }),
        refused('너무 큰 배지', { width: '4000', height: '4000' }),
        refused('잘못된 색', { color: 'rgb(0,0,0)' }),
        refused('잘못된 굵기', { fontWeight: '450' }),
        refused('너무 작은 글자', { fontSize: '3' }),
        refused('숫자가 아닌 너비', { width: 'wide' }),
        ...['1', '2', '7'].map(cover),
        cover('1'),
        ...['3', '4', '5', '999'].map(cover),
        ...['1.5', 'abc'].map((id) => ({ ...cover(id), intended: NUMERIC_ID })),
        ...Array.from({ length: PUBLIC_LIMIT + 1 }, (_, index) => ({
            name: `배지 한도 ${index}`,
            request: { path: IMAGE, headers: { 'x-forwarded-for': LIMITED_CLIENT } },
            pictureTolerance: TOLERANCE,
            normalize: [LIMIT],
            additions: ['header etag'],
            intended: index === PUBLIC_LIMIT ? OWN_LIMIT : undefined,
        })),
    ],
}
