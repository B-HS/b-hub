import type { Actor } from '../session'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec } from '../types'

const IMAGES = '/api/blog/images'
const MESSAGES = '/api/blog/messages'
const LINKS = '/api/blog/admin/site-links'
const SETTINGS = '/api/blog/admin/site-settings'
const VERSION_KEY = 'version'
const UNKNOWN_ID = '99999999-9999-4999-8999-999999999999'
const GUARD_FIRST = { status: 401, reason: '토큰 검증이 필드 비교보다 먼저' }

const RANDOM: Normalizer[] = [
    { pattern: /(?<=(?:about|tools)-)[0-9a-f]{8}(?![0-9a-f])/g, label: 'slug' },
    { pattern: /(?!1{8}|2{8}|3{8}|4{8})[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g, label: 'uuid' },
    { pattern: /^\d{13}\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]{43}$/g, label: 'upload-token' },
]
/** The original deletes links that break its rules whenever others are saved, so that every later version is a different one. */
const KEEPS_INVALID_LINKS = {
    normalize: [...RANDOM, { pattern: /^[0-9a-f]{64}$/g, label: 'version' }],
    ignoredTables: ['site_tools'],
}

const send = (name: string, method: string, path: string, json?: unknown, actor?: Actor, extra: Partial<RequestSpec> = {}): CompareCase => ({
    name,
    request: { method, path, ...(json === undefined ? {} : { json }), ...(actor ? { actor } : {}), ...extra },
    normalize: RANDOM,
})
const get = (name: string, path: string, actor?: Actor) => send(name, 'GET', path, undefined, actor)

const guardCases = (
    [
        ['GET', IMAGES],
        ['POST', `${IMAGES}/prepare`],
        ['DELETE', `${IMAGES}/${UNKNOWN_ID}`],
        ['POST', MESSAGES, { body: '메시지' }],
        ['DELETE', `${MESSAGES}/compare-message-1`],
        ['GET', LINKS],
        ['PUT', LINKS, { version: 'x', about: [], tools: [] }],
        ['GET', SETTINGS],
    ] as const
).flatMap(([method, path, json]) => [
    send(`${method} ${path} 비로그인`, method, path, json),
    send(`${method} ${path} 일반 사용자`, method, path, json, 'user'),
])

const readVersion = ({ body }: CapturedResponse) => ({
    [VERSION_KEY]: (JSON.parse(body) as { data?: { version?: string } }).data?.version ?? '',
})
const loadVersion = (name: string, path: string): CompareCase => ({
    ...get(name, path, 'admin'),
    save: readVersion,
    additions: ['body.data.invalid'],
})
const replace = (name: string, path: string, json: Record<string, unknown>, hasVersion = true): CompareCase => ({
    name,
    request: (saved) => ({ method: 'PUT', path, actor: 'admin', json: { version: hasVersion ? saved[VERSION_KEY] : 'old', ...json } }),
    normalize: RANDOM,
})

const keepingInvalidLinks = (compareCase: CompareCase): CompareCase => ({ ...compareCase, ...KEEPS_INVALID_LINKS })

const link = (id: number | null, label: string, extra: Record<string, unknown> = {}) => ({
    id,
    label,
    href: 'https://example.test/a',
    icon: 'link',
    isHide: false,
    ...extra,
})
const PROFILE = {
    name: ' 새 이름 ',
    handle: 'handle',
    roleLabel: '개발자',
    tagline: '소개 "따옴표"',
    logBio: '',
    startedOn: '2021-01-02',
    location: '',
}

const prepareUpload: CompareCase = {
    ...send('이미지 준비', 'POST', `${IMAGES}/prepare`, undefined, 'admin'),
    save: ({ body }) => {
        const { data } = JSON.parse(body) as { data: { assetId: string; s3Key: string; uploadToken: string } }
        return { assetId: data.assetId, s3Key: data.s3Key, uploadToken: data.uploadToken }
    },
}
const completeUpload = (name: string, changes: Record<string, unknown>, intended?: CompareCase['intended']): CompareCase => ({
    name,
    request: ({ assetId, s3Key, uploadToken }) => ({
        method: 'POST',
        path: `${IMAGES}/complete`,
        json: { assetId, s3Key, uploadToken, sizeBytes: 123, width: 10, height: 0, ...changes },
    }),
    normalize: RANDOM,
    ...(intended ? { intended } : {}),
})

export const blogSiteSuite: CompareSuite = {
    name: 'blog-site',
    cases: [
        get('도구', '/api/blog/tools'),
        get('사이트 링크', '/api/blog/site-links'),
        get('사이트 설정', '/api/blog/site-settings'),
        ...guardCases,
        get('메시지 목록', `${MESSAGES}/user/compare-user-admin`),
        get('메시지 첫 쪽', `${MESSAGES}/user/compare-user-admin?size=1`),
        get('메시지 둘째 쪽', `${MESSAGES}/user/compare-user-admin?size=1&page=2`),
        get('메시지 없는 사용자', `${MESSAGES}/user/unknown`),
        get('메시지 잘못된 쪽', `${MESSAGES}/user/compare-user-admin?page=0`),
        get('메시지 너무 큰 쪽', `${MESSAGES}/user/compare-user-admin?size=101`),
        get('프로필', `${MESSAGES}/user/compare-user-admin/profile`),
        get('프로필 없는 사용자', `${MESSAGES}/user/unknown/profile`),
        send('메시지 작성', 'POST', MESSAGES, { body: '새 메시지' }, 'admin'),
        send(
            '그림 메시지 작성',
            'POST',
            MESSAGES,
            {
                body: '그림',
                imageIds: ['22222222-2222-4222-8222-222222222222', '11111111-1111-4111-8111-111111111111'],
                replyToId: 'compare-message-1',
                retweetOfId: null,
            },
            'admin',
        ),
        send('메시지 빈 내용', 'POST', MESSAGES, { body: '' }, 'admin'),
        send('메시지 잘못된 그림', 'POST', MESSAGES, { body: 'a', imageIds: ['1'] }, 'admin'),
        { ...send('메시지 없는 그림', 'POST', MESSAGES, { body: 'a', imageIds: [UNKNOWN_ID] }, 'admin'), ignoredTables: ['log_events'] },
        send('메시지 지우기', 'DELETE', `${MESSAGES}/compare-message-1`, undefined, 'admin'),
        send('남의 메시지 지우기', 'DELETE', `${MESSAGES}/compare-message-4`, undefined, 'admin'),
        send('없는 메시지 지우기', 'DELETE', `${MESSAGES}/unknown`, undefined, 'admin'),
        get('이미지 목록', IMAGES, 'admin'),
        prepareUpload,
        completeUpload('이미지 완료 토큰 위조', { uploadToken: '1.a.b' }),
        completeUpload('이미지 완료 다른 키', { s3Key: 'other.webp' }, GUARD_FIRST),
        completeUpload('이미지 완료 크기 없음', { sizeBytes: 0 }),
        completeUpload('이미지 완료 너비 누락', { width: -1 }),
        completeUpload('이미지 완료', {}),
        { ...completeUpload('이미지 완료 두 번', {}), ignoredTables: ['log_events'] },
        send('이미지 지우기', 'DELETE', `${IMAGES}/11111111-1111-4111-8111-111111111111`, undefined, 'admin'),
        send('접두어 있는 이미지 지우기', 'DELETE', `${IMAGES}/22222222-2222-4222-8222-222222222222`, undefined, 'admin'),
        send('다른 곳의 이미지 지우기', 'DELETE', `${IMAGES}/44444444-4444-4444-8444-444444444444`, undefined, 'admin'),
        send('없는 이미지 지우기', 'DELETE', `${IMAGES}/${UNKNOWN_ID}`, undefined, 'admin'),
        loadVersion('링크 편집 상태', LINKS),
        replace('링크 옛 판', LINKS, { about: [], tools: [] }, false),
        replace('링크 중복', LINKS, { about: [link(1, 'a')], tools: [link(1, 'b')] }),
        replace('링크 없는 식별자', LINKS, { about: [], tools: [link(99, 'a')] }),
        replace('링크 잘못된 아이콘', LINKS, { about: [], tools: [link(1, 'a', { icon: 'rocket' })] }),
        replace('링크 도구에 메일', LINKS, { about: [], tools: [link(1, 'a', { href: 'mailto:a@example.test' })] }),
        replace('링크 http', LINKS, { about: [link(6, 'a', { href: 'http://example.test' })], tools: [] }),
        replace('링크 빈 이름', LINKS, { about: [], tools: [link(1, '  ')] }),
        replace('링크 너무 많음', LINKS, { about: [], tools: Array.from({ length: 31 }, () => link(null, 'a')) }),
        keepingInvalidLinks(
            replace('링크 바꾸기', LINKS, {
                about: [link(7, ' 깃허브 '), link(6, '연락처', { href: 'mailto:new@example.test', icon: 'mail' }), link(null, '새 소개')],
                tools: [
                    link(2, '드라이브', { isHide: true }),
                    link(null, '새 도구', { icon: 'globe' }),
                    link(1, '메일', { href: 'https://mail.gumyo.net', icon: 'mail' }),
                ],
            }),
        ),
        keepingInvalidLinks(loadVersion('설정 편집 상태', SETTINGS)),
        replace('설정 옛 판', SETTINGS, { about: [], tools: [], profile: PROFILE }, false),
        replace('설정 줄바꿈', SETTINGS, { about: [], tools: [], profile: { ...PROFILE, name: 'a\nb' } }),
        replace('설정 빈 이름', SETTINGS, { about: [], tools: [], profile: { ...PROFILE, name: ' ' } }),
        replace('설정 잘못된 날짜', SETTINGS, { about: [], tools: [], profile: { ...PROFILE, startedOn: '2021-13-01' } }),
        replace('설정 프로필 누락', SETTINGS, { about: [], tools: [] }),
        keepingInvalidLinks(replace('설정 바꾸기', SETTINGS, { about: [link(6, '연락처')], tools: [], profile: PROFILE })),
        keepingInvalidLinks(loadVersion('바꾼 설정 편집 상태', SETTINGS)),
        keepingInvalidLinks(replace('프로필 그대로', SETTINGS, { about: [link(6, '연락처')], tools: [], profile: { ...PROFILE, startedOn: null } })),
        get('바꾼 사이트 설정', '/api/blog/site-settings'),
        get('바꾼 사이트 링크', '/api/blog/site-links'),
    ],
}
