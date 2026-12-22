import { expect } from 'playwright/test'
import type { Page } from '../browser'
import type { BrowserSuite } from '../scenario'
import { confirm } from './actions'

const TITLE_HINT = /年 履歴書$/
const NAME_HINT = '猫　太郎'

const entry = (page: Page, title: string) => page.getByRole('listitem').filter({ has: page.getByRole('link', { name: new RegExp(`^${title}`) }) })

export const rirekisyoSuite: BrowserSuite = {
    app: 'rirekisyo',
    scenarios: [
        {
            name: 'GitHub 로 로그인한다',
            run: async ({ page, open, gateway }) => {
                gateway.chooseAccounts({ github: 'link' })
                await open('/')
                await expect(page).toHaveURL(/\/login$/)
                await page.getByRole('button', { name: 'GitHubでログイン' }).click()
                await expect(entry(page, '사용자 이력')).toBeVisible()
            },
        },
        {
            name: '이력서를 만들고 고치고 지운다',
            actor: 'user',
            run: async ({ page, open, select }) => {
                await open('/resume/new')
                await page.getByPlaceholder(TITLE_HINT).fill('시험 이력서')
                await page.getByPlaceholder(NAME_HINT).fill('猫 花子')
                await page.getByRole('button', { name: '作成する' }).click()
                await expect(page).toHaveURL(/\/resume\/\d+$/)
                await expect(page.getByRole('main').getByText('猫 花子').first()).toBeVisible()
                await expect(entry(page, '시험 이력서')).toBeVisible()
                expect(await select("SELECT type, user_id, is_public FROM resumes WHERE title = '시험 이력서'")).toEqual([
                    { type: 'resume', user_id: 'compare-user-normal', is_public: 0 },
                ])

                await entry(page, '시험 이력서').getByRole('button').click()
                await page.getByRole('menuitem', { name: '編集' }).click()
                await expect(page.getByPlaceholder(NAME_HINT)).toHaveValue('猫 花子')
                await page.getByPlaceholder(NAME_HINT).fill('猫 次郎')
                await page.getByRole('button', { name: /^(更新|保存)/ }).click()
                await expect(page.getByText('更新しました')).toBeVisible()
                expect(await select("SELECT JSON_UNQUOTE(JSON_EXTRACT(data, '$.name')) AS name FROM resumes WHERE title = '시험 이력서'")).toEqual([
                    { name: '猫 次郎' },
                ])

                await entry(page, '시험 이력서').getByRole('button').click()
                await page.getByRole('menuitem', { name: '削除' }).click()
                await confirm(page, '削除')
                await expect(page.getByText('削除しました')).toBeVisible()
                await expect(entry(page, '시험 이력서')).toHaveCount(0)
                expect(await select("SELECT id FROM resumes WHERE title = '시험 이력서'")).toEqual([])
            },
        },
        {
            name: 'AI 에게 이력서를 묻는다',
            actor: 'user',
            run: async ({ page, open, takeOutgoing }) => {
                await open('/')
                await expect(entry(page, '사용자 이력')).toBeVisible()
                await page.getByRole('button', { name: 'AIアシスタントを開く' }).click()
                const panel = page.getByRole('dialog', { name: 'AIアシスタント' })
                const refresh = panel.getByRole('button', { name: 'モデル一覧を更新' })
                const model = panel.getByText('GPT A')
                await expect(refresh.or(model).first()).toBeVisible()
                if (!(await model.isVisible())) await refresh.click()
                await expect(model).toBeVisible()
                await panel.getByRole('textbox').fill('자기소개를 다듬어 줘')
                takeOutgoing()
                await panel.getByRole('button', { name: '送信' }).click()
                await expect(panel.getByText('코덱스')).toBeVisible()
                expect(takeOutgoing().some((request) => request.includes('자기소개를 다듬어 줘'))).toBe(true)
            },
        },
    ],
}
