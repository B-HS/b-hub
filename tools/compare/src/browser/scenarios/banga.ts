import { expect } from 'playwright/test'
import type { BrowserSuite } from '../scenario'

/** The other pages read a site on the internet, which the test cannot reach. */
const LOCAL_PAGE = '/reading'
const FIRST_PAGE = 'https://banga.gumyo.net/'

export const bangaSuite: BrowserSuite = {
    app: 'banga',
    scenarios: [
        {
            name: '손님과 일반 사용자는 들어가지 못한다',
            run: async ({ open, page, openAs }) => {
                await open(LOCAL_PAGE)
                await expect(page).toHaveURL(/\/login$/)
                const user = await openAs('user', LOCAL_PAGE)
                await expect(user).toHaveURL(/\/login$/)
            },
        },
        {
            name: '관리자가 GitHub 로 로그인한다',
            allowed: [/^500 GET banga\.gumyo\.net\//, /^화면 오류/],
            run: async ({ page, open, gateway }) => {
                gateway.chooseAccounts({ github: 'admin' })
                await open('/login')
                await Promise.all([page.waitForRequest(FIRST_PAGE), page.getByRole('button', { name: 'GitHubでログイン' }).click()])
                await open(LOCAL_PAGE)
                await expect(page.getByRole('navigation').getByText('관리자')).toBeVisible()
            },
        },
    ],
}
