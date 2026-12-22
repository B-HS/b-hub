import { expect } from 'playwright/test'
import type { Download, Locator, Page } from '../browser'

const STEP_TIMEOUT_MS = 2_000

/** Menus close and move while a page renders again, so the choice is repeated until it was accepted. */
export const chooseFromMenu = async (page: Page, trigger: Locator, item: string | RegExp) => {
    await expect(async () => {
        const entry = page.getByRole('menuitem', { name: item })
        if (!(await entry.isVisible())) await trigger.click({ timeout: STEP_TIMEOUT_MS })
        await entry.click({ timeout: STEP_TIMEOUT_MS })
    }).toPass()
}

export const confirm = (page: Page, button: string) => page.getByRole('alertdialog').getByRole('button', { name: button, exact: true }).click()

export const readDownload = async (download: Download) => {
    const chunks: Uint8Array[] = []
    for await (const chunk of await download.createReadStream()) chunks.push(chunk)
    return Buffer.concat(chunks)
}
