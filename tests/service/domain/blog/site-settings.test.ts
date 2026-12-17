import { describe, expect, mock, test } from 'bun:test'
import { createSiteLinkVersion, type SiteLinkRow } from '../../../../service/domain/blog/site-link'
import {
    createSiteSettingsService,
    createSiteSettingsVersion,
    type SiteProfileValues,
    type SiteSettingsWriteStore,
} from '../../../../service/domain/blog/site-settings'
import type { SiteSettingsReplaceInput } from '../../../../dto/blog/site-settings'

type LinkInput = SiteSettingsReplaceInput['tools'][number]

const NOW = new Date('2026-12-17T09:00:00.000Z')

const PROFILE: SiteProfileValues = {
    name: 'Hyunseok Byun',
    handle: '@B-HS',
    roleLabel: 'Frontend Developer',
    tagline: '잡식성 개발자',
    logBio: 'テッテレー',
    startedOn: '2023-04-01',
    location: 'South Korea @ Seoul',
}

const LINKS: SiteLinkRow[] = [
    { id: 1, slug: 'github', section: 'about', label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', sortOrder: 10, isHide: false },
    { id: 2, slug: 'storage', section: 'tools', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10, isHide: false },
    { id: 3, slug: 'secret', section: 'tools', label: '숨김', href: 'https://secret.example.com', icon: 'box', sortOrder: 20, isHide: true },
]

const toLinkInput = (row: SiteLinkRow): LinkInput => ({
    id: row.id,
    label: row.label,
    href: row.href,
    icon: row.icon as LinkInput['icon'],
    isHide: row.isHide,
})

const createFakeDb = (initialProfile: SiteProfileValues | null, initialLinks = LINKS) => {
    let profile = initialProfile && { ...initialProfile }
    let links = initialLinks.map((row) => ({ ...row }))
    let nextId = 100
    const writes: { kind: string; payload: unknown }[] = []
    const sorted = () => [...links].sort((left, right) => left.sortOrder - right.sortOrder || left.id - right.id)

    const store: SiteSettingsWriteStore = {
        deleteSiteLinks: async (ids) => {
            writes.push({ kind: 'deleteSiteLinks', payload: ids })
            links = links.filter((row) => !ids.includes(row.id))
        },
        updateSiteLink: async (id, values) => {
            writes.push({ kind: 'updateSiteLink', payload: { id, values } })
            links = links.map((row) => (row.id === id ? { ...row, ...values } : row))
        },
        insertSiteLinks: async (values) => {
            writes.push({ kind: 'insertSiteLinks', payload: values })
            links = [...links, ...values.map(({ createdAt: _c, updatedAt: _u, ...value }) => ({ ...value, id: nextId++ }))]
        },
        listSiteLinks: async () => sorted(),
        getSiteProfile: async () => profile,
        insertSiteProfile: async (values) => {
            writes.push({ kind: 'insertSiteProfile', payload: values })
            const { id: _id, createdAt: _c, updatedAt: _u, ...next } = values
            profile = next
        },
        updateSiteProfile: async (values) => {
            writes.push({ kind: 'updateSiteProfile', payload: values })
            const { updatedAt: _u, ...next } = values
            profile = next
        },
    }
    const db = {
        getSiteProfile: mock(async () => profile),
        getVisibleSiteLinks: mock(async () => sorted().filter((row) => !row.isHide)),
        listSiteLinks: mock(async () => sorted()),
        runLockedSiteSettingsWrite: mock(
            async <T>(
                write: (locked: { profile: SiteProfileValues | null; links: SiteLinkRow[] }, writeStore: SiteSettingsWriteStore) => Promise<T>,
            ) => write({ profile, links: sorted() }, store),
        ),
    }
    return { db, writes, current: () => ({ profile, links: sorted() }) }
}

const createService = (profile: SiteProfileValues | null = PROFILE, links = LINKS) => {
    const fake = createFakeDb(profile, links)
    const service = createSiteSettingsService({ db: fake.db, now: () => NOW, createSlugSuffix: () => 'abcd0001' })
    return { ...fake, service }
}

const createRequest = (profile: SiteProfileValues | null = PROFILE, overrides: Partial<SiteSettingsReplaceInput> = {}): SiteSettingsReplaceInput => ({
    version: createSiteSettingsVersion(profile, LINKS),
    profile: PROFILE,
    about: LINKS.filter((row) => row.section === 'about').map(toLinkInput),
    tools: LINKS.filter((row) => row.section === 'tools').map(toLinkInput),
    ...overrides,
})

describe('createSiteSettingsService.getPublic', () => {
    test('프로필과 숨기지 않은 링크를 구역별로 준다', async () => {
        const { service } = createService()

        const result = await service.getPublic()

        expect(Object.keys(result)).toEqual(['profile', 'about', 'tools'])
        expect(result.profile).toEqual(PROFILE)
        expect(result.about.map((link) => link.id)).toEqual([1])
        expect(result.tools.map((link) => link.id)).toEqual([2])
        expect(JSON.stringify(result)).not.toContain('isHide')
    })

    test('프로필 행이 없으면 profile 은 null 이다', async () => {
        const { service } = createService(null)

        expect((await service.getPublic()).profile).toBeNull()
    })
})

describe('createSiteSettingsService.getAdmin', () => {
    test('version · 프로필 · 숨김 포함 링크를 준다', async () => {
        const { service } = createService()

        const result = await service.getAdmin()

        expect(Object.keys(result)).toEqual(['version', 'profile', 'about', 'tools'])
        expect(result.version).toBe(createSiteSettingsVersion(PROFILE, LINKS))
        expect(result.tools.map((link) => [link.id, link.isHide])).toEqual([
            [2, false],
            [3, true],
        ])
    })

    test('version 은 프로필 값 하나만 바뀌어도 달라지고 링크 version 과도 다르다', () => {
        const version = createSiteSettingsVersion(PROFILE, LINKS)

        expect(createSiteSettingsVersion({ ...PROFILE }, [...LINKS].reverse())).toBe(version)
        expect(createSiteSettingsVersion({ ...PROFILE, logBio: '' }, LINKS)).not.toBe(version)
        expect(createSiteSettingsVersion({ ...PROFILE, startedOn: null }, LINKS)).not.toBe(version)
        expect(createSiteSettingsVersion(null, LINKS)).not.toBe(version)
        expect(version).not.toBe(createSiteLinkVersion(LINKS))
    })
})

describe('createSiteSettingsService.replaceAll', () => {
    test('값이 같으면 프로필 · 링크 모두 쓰지 않는다(updated_at 유지)', async () => {
        const { service, writes } = createService()

        const result = await service.replaceAll(createRequest())

        expect(writes).toEqual([])
        expect(result.version).toBe(createSiteSettingsVersion(PROFILE, LINKS))
    })

    test('프로필이 바뀌면 프로필만 updated_at 과 함께 쓴다', async () => {
        const { service, writes } = createService()
        const nextProfile = { ...PROFILE, roleLabel: 'Software Engineer' }

        const result = await service.replaceAll(createRequest(PROFILE, { profile: nextProfile }))

        expect(writes).toEqual([{ kind: 'updateSiteProfile', payload: { ...nextProfile, updatedAt: NOW } }])
        expect(result.profile).toEqual(nextProfile)
        expect(result.version).toBe(createSiteSettingsVersion(nextProfile, LINKS))
    })

    test('프로필 행이 없으면 id 1 로 만든다', async () => {
        const { service, writes } = createService(null)

        const result = await service.replaceAll(createRequest(null))

        expect(writes).toEqual([{ kind: 'insertSiteProfile', payload: { ...PROFILE, id: 1, createdAt: NOW, updatedAt: NOW } }])
        expect(result.profile).toEqual(PROFILE)
    })

    test('프로필과 링크를 한 번의 잠금 안에서 함께 쓴다', async () => {
        const { service, writes, db } = createService()
        const request = createRequest()

        await service.replaceAll({ ...request, profile: { ...PROFILE, tagline: '새 소개' }, tools: [request.tools[1]] })

        expect(db.runLockedSiteSettingsWrite).toHaveBeenCalledTimes(1)
        expect(writes.map(({ kind }) => kind)).toEqual(['updateSiteProfile', 'deleteSiteLinks', 'updateSiteLink'])
    })

    test('링크가 01 규칙 그대로 새로 만들어진다', async () => {
        const { service, writes } = createService()
        const request = createRequest()

        const result = await service.replaceAll({
            ...request,
            about: [...request.about, { id: null, label: '이메일', href: 'mailto:hs@gumyo.net', icon: 'mail', isHide: false }],
        })

        expect(writes).toEqual([
            {
                kind: 'insertSiteLinks',
                payload: [
                    {
                        section: 'about',
                        label: '이메일',
                        href: 'mailto:hs@gumyo.net',
                        icon: 'mail',
                        isHide: false,
                        sortOrder: 20,
                        slug: 'about-abcd0001',
                        createdAt: NOW,
                        updatedAt: NOW,
                    },
                ],
            },
        ])
        expect(result.about.map((link) => link.slug)).toEqual(['github', 'about-abcd0001'])
    })

    test('version 이 다르면 409 이고 프로필 · 링크 모두 그대로다', async () => {
        const { service, writes, current } = createService()

        await expect(
            service.replaceAll(createRequest(PROFILE, { version: createSiteLinkVersion(LINKS), profile: { ...PROFILE, name: '바뀐 이름' } })),
        ).rejects.toMatchObject({ code: 'BLOG_SITE_LINK_CONFLICT', statusCode: 409 })
        expect(writes).toEqual([])
        expect(current().profile).toEqual(PROFILE)
    })

    test('다른 곳에서 프로필만 바뀌어도 옛 version 은 409 다', async () => {
        const { service, writes } = createService({ ...PROFILE, location: 'Tokyo' })

        await expect(service.replaceAll(createRequest(PROFILE))).rejects.toMatchObject({ code: 'BLOG_SITE_LINK_CONFLICT' })
        expect(writes).toEqual([])
    })

    test('링크가 DB 에 없는 id 로 409 면 프로필도 쓰지 않는다', async () => {
        const { service, writes, current } = createService()
        const request = createRequest()

        await expect(
            service.replaceAll({
                ...request,
                profile: { ...PROFILE, name: '바뀐 이름' },
                tools: [...request.tools, { ...request.tools[0], id: 99 }],
            }),
        ).rejects.toMatchObject({ code: 'BLOG_SITE_LINK_CONFLICT', statusCode: 409 })
        expect(writes).toEqual([])
        expect(current().profile).toEqual(PROFILE)
    })

    test('링크 id 가 두 번 나와 400 이면 잠그지 않고 프로필도 쓰지 않는다', async () => {
        const { service, writes, db } = createService()
        const request = createRequest()

        await expect(
            service.replaceAll({ ...request, profile: { ...PROFILE, name: '바뀐 이름' }, about: [...request.about, request.tools[0]] }),
        ).rejects.toMatchObject({ code: 'VALIDATION_ERROR', statusCode: 400 })
        expect(db.runLockedSiteSettingsWrite).not.toHaveBeenCalled()
        expect(writes).toEqual([])
    })
})
