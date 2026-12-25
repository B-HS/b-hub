import type { CompareSuite, Normalizer } from '../types'

const text = { ko: '한', en: 'en', jp: '日' }
const company = {
    name: text,
    period: text,
    location: text,
    role: text,
    projects: [{ title: text, description: [text], skills: ['Rust'], site: 'https://example.test' }],
}
export const webResume = {
    profile: {
        firstName: '이름',
        lastName: '성',
        firstNameReading: text,
        lastNameReading: text,
        jobTitle: text,
        birthday: text,
        location: text,
        email: 'a@example.test',
        github: 'g',
        blog: 'b',
        introduce: [text],
    },
    seo: { title: text, description: text },
    labels: { workExperience: text, projects: text, skills: text, etc: text },
    workExperiences: [{ ...company, projects: [{ title: text, description: [], skills: [] }] }],
    personalProjects: company,
    skillGroups: [{ name: text, items: ['a'] }],
    additionalExperiences: [{ period: text, description: text }],
}
export const cv = {
    name: '이름',
    kana: 'かな',
    summary: '요약',
    experience: { environments: 'e', languages: 'l', frameworks: 'f', infrastructure: 'i', tools: 't' },
    overview: [{ title: 't', period: 'p', content: 'c', tech_stack: 's' }],
    jobs: [],
}
const contact = { furigana: 'f', postal: 'p', address: 'a', phone: 'p', email: 'e' }
export const japaneseResume = {
    name_furigana: 'ふ',
    name: '名',
    gender: '男',
    birthday_year: '2000',
    birthday_month: '1',
    birthday_day: '1',
    age: '26',
    photo: 'data:',
    contact,
    emergency: contact,
    history: [{ year: '2020', month: '4', content: '入学' }],
    qualifications: [],
    self_promotion: '',
    commuting_hours: '1',
    commuting_minutes: '0',
    dependents: '0',
    marital_status: '無',
    spouse_obligation: '',
    objective: '',
    creation_year: '2026',
    creation_month: '1',
    creation_day: '1',
}

/** The original also moves the time of the last update when only the title or the visibility changes. */
export const UPDATED_BY_CONTENT: Normalizer = { pattern: /(?<="updated_at":")[^"]+/g, label: 'updated_at' }

const REVISION = ['body.data.revision']
const SAVED = ['body.data.updatedAt', ...REVISION]

export const resumeSuite: CompareSuite = {
    name: 'resume',
    cases: [
        { name: '공개 웹 이력서', request: { path: '/api/resume/public/web' }, additions: REVISION },
        { name: '비로그인 목록', request: { path: '/api/resume' } },
        { name: '목록', request: { path: '/api/resume', actor: 'user' } },
        { name: '종류별 목록', request: { path: '/api/resume?type=cv&page=1&limit=1', actor: 'user' } },
        { name: '두 번째 쪽', request: { path: '/api/resume?page=2&limit=2', actor: 'user' } },
        { name: '빈 목록', request: { path: '/api/resume', actor: 'other' } },
        ...['type=none', 'page=0', 'limit=51', 'limit=abc'].map((query) => ({
            name: `잘못된 목록 조건 ${query}`,
            request: { path: `/api/resume?${query}`, actor: 'user' as const },
        })),
        {
            name: '상세',
            request: { path: '/api/resume/3', actor: 'user' },
            additions: ['body.data.isShownOnSite', ...REVISION],
        },
        { name: '남의 이력서', request: { path: '/api/resume/1', actor: 'user' } },
        { name: '없는 이력서', request: { path: '/api/resume/999', actor: 'user' } },
        {
            name: '숫자가 아닌 id',
            request: { path: '/api/resume/abc', actor: 'user' },
            intended: { status: 400, reason: '숫자가 아닌 id 는 잘못된 요청' },
        },
        {
            name: '웹 생성',
            request: { method: 'POST', path: '/api/resume', json: { type: 'web', title: '웹', data: webResume, isPublic: true }, actor: 'user' },
        },
        {
            name: '경력 생성과 알 수 없는 키',
            request: { method: 'POST', path: '/api/resume', json: { type: 'cv', title: '경력', data: { ...cv, extra: 1 } }, actor: 'user' },
        },
        {
            name: '이력 생성',
            request: { method: 'POST', path: '/api/resume', json: { type: 'resume', title: '이력', data: japaneseResume }, actor: 'user' },
        },
        {
            name: '종류와 내용이 다름',
            request: { method: 'POST', path: '/api/resume', json: { type: 'cv', title: '경력', data: webResume }, actor: 'user' },
        },
        { name: '없는 종류', request: { method: 'POST', path: '/api/resume', json: { type: 'none', title: '경력', data: cv }, actor: 'user' } },
        {
            name: '허용되지 않는 성별',
            request: {
                method: 'POST',
                path: '/api/resume',
                json: { type: 'resume', title: '이력', data: { ...japaneseResume, gender: 'x' } },
                actor: 'user',
            },
        },
        { name: '제목 누락', request: { method: 'POST', path: '/api/resume', json: { type: 'cv', data: cv }, actor: 'user' } },
        {
            name: '제목만 수정',
            request: { method: 'PATCH', path: '/api/resume/2', json: { title: '새 제목' }, actor: 'user' },
            additions: SAVED,
            normalize: [UPDATED_BY_CONTENT],
        },
        {
            name: '내용과 공개 수정',
            request: { method: 'PATCH', path: '/api/resume/3', json: { data: cv, isPublic: true }, actor: 'user' },
            additions: SAVED,
        },
        {
            name: '빈 수정은 수정일을 바꾸지 않음',
            request: { method: 'PATCH', path: '/api/resume/4', json: {}, actor: 'user' },
            additions: SAVED,
        },
        { name: '남의 이력서 수정', request: { method: 'PATCH', path: '/api/resume/1', json: { title: 'x' }, actor: 'user' } },
        {
            name: '관리자 웹 수정',
            request: { method: 'PATCH', path: '/api/resume/web', json: webResume, actor: 'admin' },
            additions: ['body.data.webResume', ...SAVED],
        },
        { name: '일반 사용자의 웹 수정', request: { method: 'PATCH', path: '/api/resume/web', json: webResume, actor: 'user' } },
        { name: '필드가 빠진 웹 수정', request: { method: 'PATCH', path: '/api/resume/web', json: { profile: webResume.profile }, actor: 'admin' } },
        { name: '수정 뒤 공개 웹 이력서', request: { path: '/api/resume/public/web' }, additions: REVISION },
        { name: '남의 이력서 삭제', request: { method: 'DELETE', path: '/api/resume/1', actor: 'user' } },
        { name: '삭제', request: { method: 'DELETE', path: '/api/resume/3', actor: 'user' } },
        { name: '이미 삭제한 이력서', request: { method: 'DELETE', path: '/api/resume/3', actor: 'user' } },
    ],
}
