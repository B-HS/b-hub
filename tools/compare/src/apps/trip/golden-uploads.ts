/**
 * Asks the original which uploads it purges, and writes that down for a test of the new hub. Unlike the other golden files this one needs a
 * database, so it has a command of its own: `bun run src/apps/trip/golden-uploads.ts` with the settings of a comparison.
 */
import { resolve } from 'node:path'
import { runMysql } from '../../database'
import { ACTION_PATH } from '../../platform'
import { createUpstreamServer } from '../../upstream'
import { SITES_ORIGIN } from '../../origins'
import { tripApp } from './app'

const GOLDEN_FILE = resolve(import.meta.dir, '../../../golden/trip/unused-uploads.json')
const PURGE_FILE = 'src/entities/trip/upload/upload-purge.repository.ts'
const DATABASE = 'trip_origin'
const OWNER_ID = '0a000000-0000-4000-8000-000000000001'
const PUBLIC_URL = 'https://images.example.test'
const DELETION_PATTERN = /^DELETE \/r2\/[^/]+\/(.*)$/
const OLD_HOURS = 25

type Upload = { key: string; hours: number; ids: string[] }
type References = {
    attachments: { uploadId: string | null; url: string }[]
    profile: { image: string | null; bannerUrl: string | null; bannerUploadId: string | null }
    posts: { body: unknown; isHidden: boolean }[]
}
type Case = { name: string; uploads: Upload[]; references: Partial<References> }

const idOf = (index: number) => `0e000000-0000-4000-8000-${String(index).padStart(12, '0')}`
const KEY = 'uploads/post/2026/1f0c9a52-6d3e-4b7a-9c11-2a5b8e4d7f60.png'
const NAME = KEY.split('/').at(-1) ?? ''
const URL_OF_KEY = `${PUBLIC_URL}/${KEY}`
const ENCODED = `/_next/image?url=${encodeURIComponent(URL_OF_KEY)}&w=640&q=75`
const ID = idOf(1)

const uploadOf = (key = KEY, hours = OLD_HOURS, ids = [ID]): Upload => ({ key, hours, ids })
const caseOf = (name: string, references: Partial<References> = {}, uploads = [uploadOf()]): Case => ({ name, uploads, references })
const attachedTo = (url: string, uploadId: string | null = null) => ({ attachments: [{ url, uploadId }] })
const shownBy = (profile: Partial<References['profile']>) => ({ profile: { image: null, bannerUrl: null, bannerUploadId: null, ...profile } })
const documentOf = (...content: unknown[]) => ({ type: 'doc', content })
const imageOf = (src: string) => ({ type: 'image', attrs: { src, alt: null } })
const writtenIn = (body: unknown, isHidden = false) => ({ posts: [{ body, isHidden }] })

/** Every way in which an address was seen, in every column that can hold one. */
const ADDRESSES = {
    그대로: URL_OF_KEY,
    '쿼리가 붙은': `${URL_OF_KEY}?w=1#a`,
    'Next.js 가 감싼': ENCODED,
    '옛 도메인의': `https://old.example.test/${KEY}`,
    '이름만 있는': NAME,
    '대문자로 바뀐': URL_OF_KEY.toUpperCase(),
    '이름이 잘린': URL_OF_KEY.slice(0, -1),
    '다른 확장자의': URL_OF_KEY.replace('.png', '.webp'),
    다른: `${PUBLIC_URL}/uploads/post/2026/other.png`,
}

const CASES: Case[] = [
    caseOf('아무도 쓰지 않는 그림'),
    caseOf('하루가 지나지 않은 그림', {}, [uploadOf(KEY, 23)]),
    caseOf('번호로 붙은 그림', attachedTo('https://example.test/a', ID)),
    caseOf('번호로 붙은 대문', shownBy({ bannerUploadId: ID })),
    ...Object.entries(ADDRESSES).flatMap(([kind, url]) => [
        caseOf(`첨부에 있는 ${kind} 주소`, attachedTo(url)),
        caseOf(`사진에 있는 ${kind} 주소`, shownBy({ image: url })),
        caseOf(`대문에 있는 ${kind} 주소`, shownBy({ bannerUrl: url })),
        caseOf(`글에 있는 ${kind} 주소`, writtenIn(documentOf(imageOf(url)))),
    ]),
    caseOf('숨긴 글의 그림', writtenIn(documentOf(imageOf(URL_OF_KEY)), true)),
    caseOf('목록 안의 그림', writtenIn(documentOf({ type: 'bulletList', content: [{ type: 'listItem', content: [imageOf(URL_OF_KEY)] }] }))),
    caseOf('글의 링크', writtenIn(documentOf({ type: 'text', text: 'a', marks: [{ type: 'link', attrs: { href: URL_OF_KEY } }] }))),
    caseOf('글자로 적은 주소', writtenIn(documentOf({ type: 'text', text: `보기: ${URL_OF_KEY} 끝` }))),
    caseOf('이름이 칸의 이름인 글', writtenIn({ [NAME]: 'a' })),
    caseOf('그림이 없는 글', writtenIn(documentOf({ type: 'paragraph' }))),
    caseOf('빗금이 없는 키', attachedTo(`${PUBLIC_URL}/a.png`), [uploadOf('a.png')]),
    caseOf('밑줄이 다른 글자와 맞는 이름', attachedTo(`${PUBLIC_URL}/uploads/post/2026/aXb.png`), [uploadOf('uploads/post/2026/a_b.png')]),
    caseOf('이름의 뒷부분이 같은 그림', attachedTo(`${PUBLIC_URL}/uploads/post/2026/ab.png`), [uploadOf('uploads/post/2026/b.png')]),
    caseOf('같은 키의 두 기록', {}, [uploadOf(KEY, OLD_HOURS, [ID, idOf(2)])]),
    caseOf('하나만 붙은 같은 키의 두 기록', attachedTo('https://example.test/a', ID), [uploadOf(KEY, OLD_HOURS, [ID, idOf(2)])]),
    caseOf(
        '여러 그림',
        { ...attachedTo(`${PUBLIC_URL}/uploads/booking/2026/1.png`), ...writtenIn(documentOf(imageOf(`${PUBLIC_URL}/uploads/post/2025/3.gif`))) },
        ['booking/2026/1.png', 'avatar/2026/2.jpg', 'post/2025/3.gif', 'banner/2024/4.avif', 'post/2026/5.webp'].map((name, index) =>
            uploadOf(`uploads/${name}`, OLD_HOURS + index, [idOf(index + 1)]),
        ),
    ),
]

const quote = (value: string | null) => (value === null ? 'NULL' : `'${value.replaceAll('\\', '\\\\').replaceAll("'", "\\'")}'`)

const toSql = ({ uploads, references: { attachments = [], profile, posts = [] } }: Case) =>
    [
        'DELETE FROM trip_post; DELETE FROM trip_trip;',
        'UPDATE trip_user SET image = NULL, banner_url = NULL, banner_upload_id = NULL; DELETE FROM trip_upload;',
        ...uploads.flatMap(({ key, hours, ids }) =>
            ids.map(
                (id) =>
                    `INSERT INTO trip_upload (id, owner_id, kind, \`key\`, url, mime, size, created_at) VALUES (${quote(id)}, '${OWNER_ID}', 'post', ${quote(key)}, '', 'image/png', 1, NOW(3) - INTERVAL ${hours} HOUR);`,
            ),
        ),
        `INSERT INTO trip_trip (id, owner_id, title, destination, start_date, end_date) VALUES ('trip', '${OWNER_ID}', '', '', '2026-01-01', '2026-01-01');`,
        "INSERT INTO trip_booking (id, trip_id, title) VALUES ('booking', 'trip', '');",
        ...attachments.map(
            ({ uploadId, url }, index) =>
                `INSERT INTO trip_booking_attachment (id, booking_id, url, upload_id) VALUES ('${index}', 'booking', ${quote(url)}, ${quote(uploadId)});`,
        ),
        ...(profile
            ? [
                  `UPDATE trip_user SET image = ${quote(profile.image)}, banner_url = ${quote(profile.bannerUrl)}, banner_upload_id = ${quote(profile.bannerUploadId)} WHERE id = '${OWNER_ID}';`,
              ]
            : []),
        ...posts.map(
            ({ body, isHidden }, index) =>
                `INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt, deleted_at) SELECT '${index}', id, '${OWNER_ID}', '', ${quote(JSON.stringify(body))}, '', ${isHidden ? 'NOW()' : 'NULL'} FROM trip_board LIMIT 1;`,
        ),
    ].join('\n')

await tripApp.prepare()
await tripApp.reset({ origin: 'origin', rust: 'origin' })
const upstream = createUpstreamServer('origin', [])
const server = await tripApp.startServer('origin', 'origin')
try {
    const cases = []
    for (const input of CASES) {
        await runMysql(toSql(input), DATABASE)
        const response = await fetch(`${server.baseUrl}${ACTION_PATH}`, {
            method: 'POST',
            headers: { 'content-type': 'application/json' },
            body: JSON.stringify({ file: PURGE_FILE, name: 'purgeOrphanedUploads', args: [] }),
        })
        const { scanned }: { scanned: number } = JSON.parse(await response.text())
        const deleted = upstream.takeRequests().flatMap((request) => DELETION_PATTERN.exec(request)?.[1] ?? [])
        cases.push({ input, output: { scanned, deleted: deleted.toSorted() } })
    }
    const origin = { revision: SITES_ORIGIN.revision, file: PURGE_FILE }
    const lines = cases.map((entry) => `        ${JSON.stringify(entry)}`).join(',\n')
    await Bun.write(GOLDEN_FILE, `{\n    "origin": ${JSON.stringify(origin)},\n    "cases": [\n${lines}\n    ]\n}\n`)
    process.stdout.write(`${cases.length}개를 적었습니다\n`)
} finally {
    await server.stop()
    upstream.stop()
}
