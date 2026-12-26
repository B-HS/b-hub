import { resolve } from 'node:path'
import { defineGolden } from './types'

type Json = null | boolean | number | string | Json[] | { [name: string]: Json }
type Policy = { file: string; name: string; image: string }

const HTTPS = 'https://example.com'
const VIDEO = 'https://www.youtube.com/watch?v=dQw4w9WgXcQ'

const doc = (...content: Json[]): Json => ({ type: 'doc', content })
const text = (value: Json, marks?: Json): Json => ({ type: 'text', text: value, ...(marks !== undefined && { marks }) })
const paragraph = (...content: Json[]): Json => ({ type: 'paragraph', content })
const item = (...content: Json[]): Json => ({ type: 'listItem', content })
const mark = (type: Json, attrs?: Json): Json => ({ type, ...(attrs !== undefined && { attrs }) })
const node = (type: Json, attrs?: Json, content?: Json): Json => ({
    type,
    ...(attrs !== undefined && { attrs }),
    ...(content !== undefined && { content }),
})
const link = (attrs: Json) => paragraph(text('a', [mark('link', attrs)]))
/** The number counts the levels of objects and lists, where the text itself is the last one. */
const quoted = (depth: number): Json =>
    Array.from({ length: depth }).reduce<Json>((inner) => ({ type: 'blockquote', content: [inner] }), paragraph(text('a')))

const STRUCTURES: Json[] = [
    ...[
        null,
        1,
        'doc',
        [],
        {},
        paragraph(text('a')),
        text('a'),
        { type: 'doc' },
        doc(),
        { type: 'doc', content: 'a' },
        { type: 'doc', content: null },
    ],
    ...[
        doc(null),
        doc(text('a')),
        doc(doc(paragraph(text('a')))),
        doc({ type: ['paragraph'], content: 1 }),
        doc(node('table')),
        doc(node('Paragraph')),
    ],
    { ...(doc(paragraph(text('a'))) as object), marks: [mark('bold')], attrs: { a: 1 }, extra: true },
    doc(paragraph(), paragraph(text('  '), node('hardBreak'))),
    doc(paragraph(text('\u{feff}\u{3000}'))),
    doc(paragraph(text('\u{85}'))),
    doc(paragraph(text('\u{200b}'))),
    ...['', 1, null].map((value) => doc(paragraph(text(value)))),
    doc(paragraph({ type: 'text' })),
    doc(paragraph(text('a'), text('b'), node('hardBreak'), text('c'), text('d', [mark('bold')]), text('e', [mark('bold')]), text('f'))),
    doc(paragraph({ type: 'text', text: 'a', content: 1, attrs: { a: 1 } })),
    doc(paragraph(node('hardBreak', { a: 1 }, []))),
    doc(paragraph(text('a'), node('hardBreak', undefined, [text('b')]))),
    doc(paragraph({ type: 'hardBreak', marks: [mark('bold')] }, text('a'))),
    doc(paragraph(paragraph(text('a')))),
    doc({ type: 'paragraph', content: [text('a')], marks: [mark('bold')] }),
    doc({ type: 'paragraph', content: [text('a')], marks: 0 }),
    doc({ type: 'paragraph', content: [text('a')], marks: 'bold' }),
    doc(node('blockquote', undefined, [])),
    doc(node('blockquote', {}, [paragraph(text('a')), node('blockquote', null, [paragraph()])])),
    doc(node('bulletList', undefined, [item(paragraph(text('a')), node('bulletList', undefined, [item(paragraph(text('b')))]))])),
    ...[[], [paragraph(text('a'))], [item()], [item(node('heading', { level: 2 }, [text('a')]))], [item(paragraph(), text('a'))]].map((content) =>
        doc(node('bulletList', undefined, content)),
    ),
    doc(item(paragraph(text('a')))),
    doc(node('codeBlock', undefined, [text('a'), text('b')])),
    doc(node('codeBlock', undefined, [text('a', [mark('bold')])])),
    doc(node('codeBlock', undefined, [text('a'), node('hardBreak')])),
    doc(paragraph(text('a')), node('horizontalRule')),
    doc(node('horizontalRule')),
    doc(quoted(48)),
    doc(quoted(47)),
    doc(paragraph(text('a')), { type: 'paragraph', attrs: Array.from({ length: 97 }).reduce<Json>((inner) => [inner], 1) }),
    doc(paragraph(text('a')), { type: 'paragraph', attrs: Array.from({ length: 96 }).reduce<Json>((inner) => [inner], 1) }),
]

const MARKS: Json[] = [
    ...[[], null, false, '', {}, 'bold', [null], ['bold'], [{}], [mark('superscript')], [mark('underline')], [mark('code')]],
    [mark('strike'), mark('italic'), mark('bold'), mark('link', { href: HTTPS })],
    [mark('bold'), mark('bold')],
    [mark('bold'), mark('code')],
    [mark('link', { href: HTTPS }), mark('link', { href: `${HTTPS}/b` })],
    [mark('bold', { a: 1 })],
].map((marks) => doc(paragraph(text('a', marks as Json))))

const LINK_PAIRS: Json[][] = [
    [{ href: HTTPS }, { class: null, href: HTTPS, target: '_blank' }],
    [{ href: HTTPS }, { href: HTTPS, class: 'c' }],
    [
        { href: HTTPS, title: 'b' },
        { href: HTTPS, title: 'c' },
    ],
]

const LINKS: Json[] = [
    ...[
        HTTPS,
        'HTTP://example.com',
        'https:/example.com',
        ' https://example.com',
        'https://',
        'javascript:alert(1)',
        'mailto:a@example.com',
        '//example.com',
        '',
        null,
        1,
        [HTTPS],
    ].map((href) => doc(link({ href }))),
    doc(link(null)),
    doc(link({ href: HTTPS, title: 'b', target: '_self', rel: 'opener', class: 'c', onclick: 'd' })),
    doc(link({ href: HTTPS, title: 7 })),
    ...LINK_PAIRS.map((pair) => doc(paragraph(...pair.map((attrs) => text('a', [mark('link', attrs)]))))),
]

const ATTRIBUTES: Json[] = [
    ...[2, 3, 1, 4, '2', null, 2.5].map((level) => doc(node('heading', { level }, [text('a')]))),
    doc(node('heading', undefined, [text('a')])),
    ...['ts', 'c++', 'a b', '', '한글', 'a_b.c-d#', 'a\n', 1, null].map((language) => doc(node('codeBlock', { language }, [text('a')]))),
    ...[3, 0, -1, 1.5, '3', null, 9007199254740991, 9007199254740992].map((start) =>
        doc(node('orderedList', { start }, [item(paragraph(text('a')))])),
    ),
    ...['1', 'a', 'A', 'i', 'I', 'b', 1, {}].map((type) => doc(node('orderedList', { type }, [item(paragraph(text('a')))]))),
    doc(node('orderedList', 'a', [item(paragraph(text('a')))])),
]

const createImages = (source: string): Json[] => [
    ...[
        source,
        `${source}?a=1`,
        source.toUpperCase(),
        'http://example.com/a.png',
        'data:image/png;base64,AAAA',
        '/api/files/avatar/3f2b8c1e-5a47-4d9e-9b3a-1c2d3e4f5a6b.png',
        '',
        null,
        [source],
    ].map((src) => doc(node('image', { src }))),
    doc(node('image')),
    doc(node('image', { height: 240.5, width: 320, title: 'b', alt: '설명', src: source, onerror: 'c' })),
    doc(node('image', { src: source, alt: 1, title: {}, width: '100%', height: -1 })),
    doc(node('image', { src: source, width: 0, height: 1e21 })),
    doc(node('image', { src: source }, [text('a')])),
    doc(paragraph(node('image', { src: source }))),
    ...[20, 21].map((length) => doc(...Array.from({ length }, () => node('image', { src: source })))),
]

const VIDEOS: Json[] = [
    ...[
        VIDEO,
        'youtu.be/a',
        '//m.youtube.com/-a',
        'http://music.youtube-nocookie.com/embed/a?b=c',
        'https://www.youtu.be/_',
        'HTTPS://www.youtube.com/a',
        'https://YouTube.com/a',
    ],
    ...[
        'https://www.youtube.com/',
        'https://www.youtube.com/?a',
        'https://youtube.com.example.com/a',
        'https://a.youtube.com/a',
        `${VIDEO} `,
        `${VIDEO}\u{3000}`,
        `${VIDEO}\u{85}`,
        'https://youtu.be/가',
        '',
        null,
    ],
]
    .map((src) => doc(node('youtube', { src })))
    .concat([
        doc(node('youtube', { src: VIDEO, start: 30, width: 320, height: 180.5, onload: 'a' })),
        doc(node('youtube', { height: '100%', width: -1, start: -1, src: VIDEO })),
        doc(node('youtube', { src: VIDEO, start: 1.5, width: null, height: 0 })),
        doc(node('youtube')),
    ])

/** The result is written as text, because the order of the names is part of what is stored. */
export const createRichTextGolden = ({ file, name, image }: Policy) =>
    defineGolden<Json>({
        name: 'rich-text',
        file: 'src/shared/lib/rich-text/parse-rich-text-document.ts',
        inputs: () => [...STRUCTURES, ...MARKS, ...LINKS, ...ATTRIBUTES, ...createImages(image), ...VIDEOS],
        call: async ({ parseRichTextDocument }, input) => {
            const policies: Record<string, unknown> = await import(resolve(process.cwd(), file))
            const result = parseRichTextDocument?.(input, policies[name]) as { ok: true; document: unknown } | { ok: false; reason: string }
            return result.ok ? JSON.stringify(result.document) : result.reason
        },
    })
