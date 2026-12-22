import { expect } from 'playwright/test'
import type { BrowserSuite } from '../scenario'

export const resumeSuite: BrowserSuite = {
    app: 'resume',
    scenarios: [
        {
            name: '손님이 세 언어로 이력서를 읽는다',
            run: async ({ page, open }) => {
                await open('/')
                await expect(page).toHaveURL(/\/ko$/)
                await expect(page.getByRole('heading', { name: '시험 회사' })).toBeVisible()
                await page.getByRole('link', { name: 'en 페이지로 이동' }).click()
                await expect(page.getByRole('heading', { name: '시험 회사 (en)' })).toBeVisible()
                await page.getByRole('link', { name: 'jp 페이지로 이동' }).click()
                await expect(page.getByRole('heading', { name: '시험 회사 (jp)' })).toBeVisible()
                await expect(page.getByRole('button', { name: '이력서 편집' })).toHaveCount(0)
            },
        },
        {
            name: '관리자가 이력서를 고친다',
            actor: 'admin',
            run: async ({ page, open, openAs, select }) => {
                await open('/ko')
                await page.getByRole('button', { name: '이력서 편집' }).click()
                const role = page.getByRole('main').getByText('시험 직함', { exact: true })
                await role.click()
                await page.keyboard.press('ControlOrMeta+A')
                await page.keyboard.insertText('바꾼 직함')
                await page.keyboard.press('Enter')
                await page.getByRole('button', { name: '저장' }).click()
                await expect(page.getByRole('button', { name: '이력서 편집' })).toBeVisible()
                await expect(page.getByRole('main').getByText('바꾼 직함')).toBeVisible()
                await expect
                    .poll(() => select("SELECT id FROM resumes WHERE JSON_UNQUOTE(JSON_EXTRACT(data, '$.profile.jobTitle.ko')) = '바꾼 직함'"))
                    .toHaveLength(1)
                const guest = await openAs(undefined, '/en')
                await expect(guest.getByText('시험 직함 (en)')).toBeVisible()
            },
        },
    ],
}
