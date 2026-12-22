import { expect } from 'playwright/test'
import type { BrowserSuite } from '../scenario'

/** The pretended weather service answers this place with an error. */
const BROKEN_PLACE = '/weather/96/127'

export const weatherSuite: BrowserSuite = {
    app: 'weather',
    scenarios: [
        {
            name: '지역을 찾아 날씨를 보고 다음에도 그 지역이 열린다',
            run: async ({ page, open }) => {
                await open('/')
                await expect(page.getByRole('heading', { name: '서울특별시', level: 1 })).toBeVisible()
                await expect(page.getByText('-3.2°')).toBeVisible()
                await page.getByRole('link', { name: '검색' }).click()
                await page.getByRole('textbox').fill('강남구')
                await page.getByRole('button', { name: '검색' }).click()
                await page.getByRole('link', { name: '서울특별시 강남구 (61, 126)' }).click()
                await expect(page).toHaveURL(/\/weather\/61\/126$/)
                const place = page.getByRole('heading', { name: /^서울특별시 .+/, level: 1 })
                await expect(place).toBeVisible()
                const chosen = (await place.textContent()) ?? ''
                await expect(page.getByText('45%')).toBeVisible()
                await expect(page.getByRole('heading', { name: '일별' })).toBeVisible()
                await open('/')
                await expect(page.getByRole('heading', { name: chosen, level: 1 })).toBeVisible()
            },
        },
        {
            name: '기상청이 답하지 않으면 그 사실을 알린다',
            allowed: [/^5\d\d GET \/api\/weather\//],
            run: async ({ page, open }) => {
                await open(BROKEN_PLACE)
                await expect(page.getByText('현재 날씨를 불러올 수 없습니다')).toBeVisible()
            },
        },
    ],
}
