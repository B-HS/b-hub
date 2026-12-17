import { describe, expect, test } from 'bun:test'
import { siteSettingsReplaceSchema } from '../../../dto/blog/site-settings'

const VALID_PROFILE = {
    name: 'Hyunseok Byun',
    handle: '@B-HS',
    roleLabel: 'Frontend Developer',
    tagline: '잡식성 개발자',
    logBio: 'テッテレー',
    startedOn: '2023-04-01',
    location: 'South Korea @ Seoul',
}
const VALID_REQUEST = {
    version: 'v1',
    profile: VALID_PROFILE,
    about: [{ id: null, label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', isHide: false }],
    tools: [],
}

const parseProfile = (profile: Record<string, unknown>) =>
    siteSettingsReplaceSchema.safeParse({ ...VALID_REQUEST, profile: { ...VALID_PROFILE, ...profile } })

describe('siteSettingsReplaceSchema', () => {
    test('프로필 값을 trim 하고 링크는 01 규칙 그대로 받는다', () => {
        const parsed = siteSettingsReplaceSchema.parse({ ...VALID_REQUEST, profile: { ...VALID_PROFILE, name: '  Hyunseok Byun  ' } })

        expect(parsed.profile).toEqual(VALID_PROFILE)
        expect(parsed.about).toEqual(VALID_REQUEST.about)
        expect(
            siteSettingsReplaceSchema.safeParse({ ...VALID_REQUEST, tools: [{ ...VALID_REQUEST.about[0], href: 'mailto:hs@gumyo.net' }] }).success,
        ).toBe(false)
    })

    test('필수 칸은 trim 뒤 1자 이상, 선택 칸은 빈 문자열을 받는다', () => {
        expect(parseProfile({ name: '   ' }).success).toBe(false)
        expect(parseProfile({ handle: '' }).success).toBe(false)
        expect(parseProfile({ roleLabel: ' ' }).success).toBe(false)
        expect(parseProfile({ tagline: '' }).success).toBe(false)
        expect(parseProfile({ logBio: '  ', location: '' }).success).toBe(true)
    })

    test('길이 경계는 trim 뒤 글자 수로 본다', () => {
        const cases = [
            ['name', 100],
            ['handle', 50],
            ['roleLabel', 100],
            ['tagline', 200],
            ['logBio', 200],
            ['location', 100],
        ] as const

        for (const [field, maxLength] of cases) {
            expect(parseProfile({ [field]: ` ${'a'.repeat(maxLength)} ` }).success).toBe(true)
            expect(parseProfile({ [field]: 'a'.repeat(maxLength + 1) }).success).toBe(false)
        }
    })

    test('startedOn 은 실제 날짜인 YYYY-MM-DD 또는 null 이다', () => {
        expect(parseProfile({ startedOn: null }).success).toBe(true)
        expect(parseProfile({ startedOn: '2024-02-29' }).success).toBe(true)
        expect(parseProfile({ startedOn: '2023-02-30' }).success).toBe(false)
        expect(parseProfile({ startedOn: '2023-02-29' }).success).toBe(false)
        expect(parseProfile({ startedOn: '2023-4-1' }).success).toBe(false)
        expect(parseProfile({ startedOn: '2023-04-01T00:00:00Z' }).success).toBe(false)
        expect(parseProfile({ startedOn: '' }).success).toBe(false)
    })

    test('줄바꿈과 제어 문자는 앞뒤에 있어도 거절한다', () => {
        expect(parseProfile({ tagline: '잡식성\n개발자' }).success).toBe(false)
        expect(parseProfile({ name: 'Hyunseok Byun\n' }).success).toBe(false)
        expect(parseProfile({ logBio: 'a\rb' }).success).toBe(false)
        expect(parseProfile({ location: 'a\tb' }).success).toBe(false)
        expect(parseProfile({ handle: '@B\u0000HS' }).success).toBe(false)
        expect(parseProfile({ roleLabel: 'a b' }).success).toBe(false)
    })

    test('profile 이 없으면 거절한다', () => {
        const { profile: _profile, ...withoutProfile } = VALID_REQUEST

        expect(siteSettingsReplaceSchema.safeParse(withoutProfile).success).toBe(false)
    })
})
