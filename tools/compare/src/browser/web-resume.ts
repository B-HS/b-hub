/** A published resume that fulfils the contract between the hub and the resume site. */
const translate = (text: string) => ({ ko: text, en: `${text} (en)`, jp: `${text} (jp)` })

const COMPANY = {
    name: translate('시험 회사'),
    period: translate('2020 - 2026'),
    location: translate('서울'),
    role: translate('개발자'),
    projects: [{ title: translate('시험 과제'), description: [translate('과제 설명')], skills: ['Rust'], site: 'https://example.test' }],
}

export const WEB_RESUME = {
    profile: {
        firstName: '현석',
        lastName: '시험',
        firstNameReading: translate('현석'),
        lastNameReading: translate('시험'),
        jobTitle: translate('시험 직함'),
        birthday: translate('2000.01.01'),
        location: translate('서울'),
        email: 'resume@example.test',
        github: 'https://github.com/example',
        blog: 'https://blog.gumyo.net',
        introduce: [translate('시험 소개')],
    },
    seo: { title: translate('시험 이력서'), description: translate('시험 이력서 설명') },
    labels: { workExperience: translate('경력'), projects: translate('프로젝트'), skills: translate('기술'), etc: translate('기타') },
    workExperiences: [COMPANY],
    personalProjects: { ...COMPANY, name: translate('개인 과제') },
    skillGroups: [{ name: translate('언어'), items: ['Rust', 'TypeScript'] }],
    additionalExperiences: [{ period: translate('2019'), description: translate('다른 경험') }],
    customSections: [],
}
