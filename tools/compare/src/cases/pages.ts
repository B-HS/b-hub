import { PAGE_NORMALIZERS, createCsrfToken, openPage, submitForm } from '../page-requests'
import type { CompareCase, CompareSuite, Normalizer } from '../types'

const SIGN_IN: Normalizer[] = [
    ...PAGE_NORMALIZERS,
    { pattern: /(?<=[?&](?:state|code_challenge)=)[^&]+/g, label: 'random' },
    { pattern: /(?<=better-auth\.state=)[^;]+/g, label: 'random' },
]
const SAME_CARD = { status: 403, reason: '로그인 화면과 같은 틀을 쓴다' }
const visit = (name: string, path: string, headers: Record<string, string> = {}): CompareCase => ({
    name,
    request: { path, headers },
    normalize: SIGN_IN,
    ignoredTables: ['verification'],
})

export const pagesSuite: CompareSuite = {
    name: 'pages',
    cases: [
        openPage('홈', '/'),
        openPage('정책', '/policy'),
        openPage('관리자 스타일', '/admin/styles.css'),
        openPage('사용자 스타일', '/manage/styles.css'),
        ...['/admin', '/manage'].flatMap((root) => [
            visit(`${root} 비로그인`, `${root}?a=1&b=가`),
            visit(`${root} 로그인 화면`, `${root}/login`),
            visit(`${root} 돌아갈 곳이 있는 로그인 화면`, `${root}/login?next=${encodeURIComponent(`${root}/x?y=1`)}`),
            visit(`${root} 다른 곳으로 돌아가는 로그인 화면`, `${root}/login?next=https://evil.test`),
            visit(`${root} 구글 로그인`, `${root}/login/social/google?next=${root}/users`),
            visit(`${root} 깃허브 로그인`, `${root}/login/social/github`),
            visit(`${root} 모르는 로그인`, `${root}/login/social/kakao`),
            visit(`${root} 어둡게`, `${root}/theme?to=dark&returnTo=${root}/login`),
            visit(`${root} 밝게`, `${root}/theme?to=light`),
            visit(`${root} 모르는 테마`, `${root}/theme?to=blue&returnTo=https://evil.test`),
            openPage(`${root} 이미 로그인한 관리자`, `${root}/login?next=${root}/x`, 'admin'),
            openPage(`${root} 이미 로그인한 사용자`, `${root}/login`, 'user'),
        ]),
        openPage('권한 없는 관리자 화면', '/admin/users', 'user', { intended: SAME_CARD }),
        openPage('없는 관리자 화면', '/admin/nothing', 'admin'),
        submitForm('토큰 없는 요청', '/admin/users/compare-user-other/role', { _csrf: '' }, 'admin'),
        submitForm('다른 사람 토큰', '/admin/users/compare-user-other/role', { _csrf: createCsrfToken('user') }, 'admin'),
        submitForm('권한 없는 요청', '/admin/users/compare-user-other/role', { role: 'admin' }, 'user', { intended: SAME_CARD }),
        submitForm('로그아웃 양식', '/admin/login/logout', {}, 'user'),
        openPage('로그아웃', '/manage/login/logout', 'other'),
        visit('비로그인 로그아웃', '/admin/login/logout'),
    ],
}
