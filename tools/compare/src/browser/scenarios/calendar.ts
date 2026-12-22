import { expect } from 'playwright/test'
import type { Locator, Page } from '../browser'
import type { BrowserSuite, Stage } from '../scenario'
import { confirm, readDownload } from './actions'

const DRAG_STEPS = 12
/** The assistant of the app asks for 25 months, more than the hub allows. It answers without the events then, as it does with the original hub. */
const TOO_LONG_RANGE = /^400 GET \/api\/calendar\/events\/range/
const FAILED_ACTION = /^500 POST calendar\.gumyo\.net\/calendar/
const FIRST_DAY = 8
const SECOND_DAY = 15
const THIRD_DAY = 17

/** Days in the middle of the shown month, so that they appear only once in the grid. */
const toDate = (day: number) => {
    const now = new Date()
    return `${now.getUTCFullYear()}-${String(now.getUTCMonth() + 1).padStart(2, '0')}-${String(day).padStart(2, '0')}`
}

const grid = (page: Page) => page.getByRole('grid', { name: '월간 달력' })
const cell = (page: Page, date: string) => grid(page).getByRole('gridcell', { name: date, exact: true })
const entry = (page: Page, title: string) => grid(page).getByRole('button', { name: new RegExp(`^${title}, `) })
const group = (page: Page, name: string) => page.getByRole('checkbox', { name, exact: true })

const openCalendar = async ({ page, open }: Stage) => {
    await open('/calendar')
    await expect(cell(page, toDate(FIRST_DAY))).toBeVisible()
    await page.waitForLoadState('networkidle')
}

const chooseFromContext = async (page: Page, target: Locator, item: string) => {
    await target.click({ button: 'right' })
    await page.getByRole('menuitem', { name: item, exact: true }).click()
}

const dragTo = async (page: Page, from: Locator, to: Locator) => {
    const [start, end] = await Promise.all([from.boundingBox(), to.boundingBox()])
    if (!start || !end) throw new Error('끌 대상이 화면에 없습니다')
    await page.mouse.move(start.x + start.width / 2, start.y + start.height / 2)
    await page.mouse.down()
    await page.mouse.move(end.x + end.width / 2, end.y + end.height / 2, { steps: DRAG_STEPS })
    await page.mouse.up()
}

const addEvent = async (page: Page, date: string, title: string, fill?: (dialog: Locator) => Promise<void>) => {
    await cell(page, date).dblclick()
    const dialog = page.getByRole('dialog', { name: '새 일정' })
    await dialog.getByLabel('제목').fill(title)
    await fill?.(dialog)
    await dialog.getByRole('button', { name: '저장' }).click()
    await expect(page.getByText('일정이 생성되었습니다.').first()).toBeVisible()
    await expect(entry(page, title).first()).toBeVisible()
}

const findEvent = async ({ select }: Stage, title: string) =>
    (
        await select(
            `SELECT user_id, summary, location, is_all_day, color, group_id,
                    DATE_FORMAT(dtstart, '%Y-%m-%d %H:%i') AS start, DATE_FORMAT(dtend, '%Y-%m-%d %H:%i') AS end
             FROM calendar_event WHERE summary = ?`,
            [title],
        )
    )[0]

export const calendarSuite: BrowserSuite = {
    app: 'calendar',
    scenarios: [
        {
            name: 'GitHub 로 로그인한다',
            run: async ({ page, open, gateway }) => {
                gateway.chooseAccounts({ github: 'link' })
                await open('/calendar')
                await expect(page).toHaveURL(/\/login$/)
                await page.getByRole('button', { name: 'GitHub로 로그인' }).click()
                await expect(page).toHaveURL('https://calendar.gumyo.net/calendar')
                await expect(group(page, '업무')).toBeVisible()
            },
        },
        {
            name: '이미 있는 일정과 반복 일정을 본다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openCalendar(stage)
                const title = page.getByRole('toolbar', { name: '달력 이동' }).getByRole('heading')
                await expect(async () => {
                    if ((await title.textContent()) !== '5월 2026') await page.getByRole('toolbar').getByRole('button', { name: '이전 달' }).click()
                    expect(await title.textContent()).toBe('5월 2026')
                }).toPass({ intervals: [50], timeout: 20_000 })
                await expect(entry(page, '회의; "주간", 정리')).toBeVisible()
                await expect(entry(page, '휴가')).toHaveAccessibleName('휴가, 2026-05-10 - 2026-05-12')
                await expect(entry(page, '생일')).toBeVisible()
                await expect(entry(page, '반복')).toHaveCount(0)
                await group(page, '집').click()
                await expect(entry(page, '반복').first()).toBeVisible()
                expect(await entry(page, '반복').count()).toBeGreaterThan(5)
                await group(page, '집').click()
                await expect(group(page, '집')).not.toBeChecked()
            },
        },
        {
            name: '일정을 만들고 고치고 옮기고 지운다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openCalendar(stage)
                await addEvent(page, toDate(FIRST_DAY), '점심 약속', async (dialog) => {
                    await dialog.getByLabel('장소').fill('강남')
                    await dialog.getByRole('checkbox', { name: '종일' }).uncheck()
                    await dialog.getByLabel('시작 시간').fill('12:00')
                    await dialog.getByLabel('종료 시간').fill('13:30')
                    await dialog.getByLabel('그룹').selectOption({ label: '업무' })
                    await dialog.getByRole('radio', { name: '파랑' }).click()
                })
                expect(await findEvent(stage, '점심 약속')).toEqual({
                    user_id: 'compare-user-normal',
                    summary: '점심 약속',
                    location: '강남',
                    is_all_day: 0,
                    color: 'bg-blue-500',
                    group_id: 'compare-group-work',
                    start: `${toDate(FIRST_DAY)} 12:00`,
                    end: `${toDate(FIRST_DAY)} 13:30`,
                })

                await chooseFromContext(page, entry(page, '점심 약속'), '일정 수정')
                const editor = page.getByRole('dialog', { name: '일정 수정' })
                await editor.getByLabel('제목').fill('저녁 약속')
                await editor.getByRole('button', { name: '저장' }).click()
                await expect(entry(page, '저녁 약속')).toBeVisible()
                await expect.poll(async () => (await findEvent(stage, '저녁 약속'))?.location).toBe('강남')

                await dragTo(page, entry(page, '저녁 약속'), cell(page, toDate(SECOND_DAY)))
                await expect(entry(page, '저녁 약속')).toHaveAccessibleName(`저녁 약속, ${toDate(SECOND_DAY)}`)
                await expect.poll(async () => String((await findEvent(stage, '저녁 약속'))?.start)).toBe(`${toDate(SECOND_DAY)} 12:00`)

                await page.reload()
                await expect(entry(page, '저녁 약속')).toHaveAccessibleName(`저녁 약속, ${toDate(SECOND_DAY)}`)
                await page.waitForLoadState('networkidle')
                await chooseFromContext(page, entry(page, '저녁 약속'), '일정 삭제')
                await confirm(page, '삭제')
                await expect(entry(page, '저녁 약속')).toHaveCount(0)
                await expect.poll(() => findEvent(stage, '저녁 약속')).toBeUndefined()
            },
        },
        {
            name: '종일 일정의 기간을 늘리고 그룹을 옮긴다',
            actor: 'user',
            fixed: '원본은 그룹만 옮겨도 종일 일정을 시간 일정으로 바꾼다',
            run: async (stage) => {
                const { page } = stage
                await openCalendar(stage)
                await addEvent(page, toDate(SECOND_DAY), '출장', async (dialog) => {
                    await dialog.getByLabel('그룹').selectOption({ label: '업무' })
                })
                await entry(page, '출장').hover()
                await dragTo(page, entry(page, '출장').getByLabel('종료일 조절'), cell(page, toDate(THIRD_DAY)))
                await expect(entry(page, '출장').first()).toHaveAccessibleName(`출장, ${toDate(SECOND_DAY)} - ${toDate(THIRD_DAY)}`)
                await expect.poll(async () => String((await findEvent(stage, '출장'))?.end)).toBe(`${toDate(THIRD_DAY + 1)} 00:00`)
                await chooseFromContext(page, entry(page, '출장').first(), '집')
                await expect.poll(async () => (await findEvent(stage, '출장'))?.group_id).toBe('compare-group-home')
                await expect(entry(page, '출장')).toHaveCount(0)
                await group(page, '집').click()
                await expect(entry(page, '출장').first()).toHaveAccessibleName(`출장, ${toDate(SECOND_DAY)} - ${toDate(THIRD_DAY)}`)
                expect((await findEvent(stage, '출장'))?.is_all_day).toBe(1)
            },
        },
        {
            name: '그룹을 만들고 고치고 숨기고 지운다',
            actor: 'user',
            run: async (stage) => {
                const { page, select } = stage
                const find = async (name: string) => (await select('SELECT color, is_visible FROM calendar_group WHERE name = ?', [name]))[0]
                await openCalendar(stage)
                await page.getByRole('button', { name: '새 그룹' }).click()
                await page.getByRole('dialog').getByLabel('그룹 이름').fill('운동')
                await page.getByRole('dialog').getByRole('radio', { name: '초록' }).click()
                await page.getByRole('dialog').getByRole('button', { name: '저장' }).click()
                await expect(group(page, '운동')).toBeVisible()
                await expect.poll(() => find('운동')).toEqual({ color: 'bg-green-500', is_visible: 1 })
                await chooseFromContext(page, group(page, '운동'), '그룹 수정')
                await page.getByRole('dialog').getByLabel('그룹 이름').fill('달리기')
                await page.getByRole('dialog').getByRole('button', { name: '저장' }).click()
                await expect(group(page, '달리기')).toBeVisible()
                await group(page, '달리기').click()
                await expect(group(page, '달리기')).not.toBeChecked()
                await expect.poll(async () => (await find('달리기'))?.is_visible).toBe(0)
                await chooseFromContext(page, group(page, '달리기'), '그룹 삭제')
                await confirm(page, '삭제')
                await expect(group(page, '달리기')).toHaveCount(0)
                await expect.poll(() => find('달리기')).toBeUndefined()
            },
        },
        {
            name: '달력 파일과 CalDAV 설정을 내려받는다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openCalendar(stage)
                const [calendar] = await Promise.all([page.waitForEvent('download'), page.getByRole('link', { name: '.ics 파일 다운로드' }).click()])
                const ics = await readDownload(calendar)
                expect(ics.toString()).toContain('BEGIN:VCALENDAR')
                expect(ics.toString()).toContain('SUMMARY:휴가')
                await page.getByRole('button', { name: 'CalDAV 프로필 저장' }).click()
                const [profile] = await Promise.all([
                    page.waitForEvent('download'),
                    page.getByRole('dialog').getByRole('button', { name: '저장' }).click(),
                ])
                expect((await readDownload(profile)).toString()).toContain('caldav-token-user')
            },
        },
        {
            name: '처음 온 사용자에게 구독이 만들어진다',
            actor: 'other',
            allowed: [/^404 GET \/api\/calendar\/subscription /],
            run: async (stage) => {
                const { page, select } = stage
                await openCalendar(stage)
                await expect(page.getByRole('link', { name: '.ics 파일 다운로드' })).toBeVisible()
                expect(await select("SELECT is_active FROM calendar_subscription WHERE user_id = 'compare-user-other'")).toEqual([{ is_active: 1 }])
            },
        },
        {
            name: 'AI 에게 일정을 묻는다',
            actor: 'user',
            allowed: [TOO_LONG_RANGE, FAILED_ACTION],
            run: async (stage) => {
                const { page, takeOutgoing } = stage
                await openCalendar(stage)
                await page.getByRole('button', { name: 'AI 어시스턴트' }).click()
                const panel = page.getByRole('complementary', { name: 'AI 어시스턴트' })
                const ask = async (question: string) => {
                    await panel.getByRole('textbox', { name: '일정에 대해 물어보세요' }).fill(question)
                    await panel.getByRole('button', { name: '보내기' }).click()
                }
                await panel.getByRole('button', { name: '모델 목록 갱신' }).click()
                await expect(panel.getByRole('button', { name: '모델', exact: true })).toHaveText('GPT A')
                await ask('오늘 일정은?')
                await expect(panel.getByText('코덱스')).toBeVisible()

                await panel.getByRole('button', { name: '모델 제공자' }).click()
                await page.getByRole('menuitemradio', { name: '내 클로드' }).click()
                await panel.getByRole('button', { name: '모델', exact: true }).click()
                await page.getByRole('menuitemradio', { name: '클로드 A' }).click()
                takeOutgoing()
                await ask('이번 달 일정은?')
                await expect(panel.getByText('안녕하세요 "따옴표"')).toBeVisible()
                const [question] = takeOutgoing().filter((request) => request.includes('api.anthropic.com/v1/messages'))
                expect(question).toContain('이번 달 일정은?')
            },
        },
    ],
}
