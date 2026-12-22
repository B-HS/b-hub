import { chromium, type Browser, type BrowserContext, type Download, type Locator, type Page } from 'playwright'
import { GATEWAY_PORT } from './gateway'
import { createBrowserCookie, type ActorName } from './sign-in'

const GATEWAY = `127.0.0.1:${GATEWAY_PORT}`
const LOCAL_NAMES = [
    '*.gumyo.net',
    'github.com',
    'accounts.google.com',
    'accounts.spotify.com',
    'example.test',
    'www.google.com',
    'fonts.googleapis.com',
    'lh3.googleusercontent.com',
    '*.r2.cloudflarestorage.com',
]
/** The browser knows no other name, so a page cannot load anything from the internet. */
const RESOLVER_RULES = [...LOCAL_NAMES.map((name) => `MAP ${name} ${GATEWAY}`), 'MAP * ~NOTFOUND', 'EXCLUDE 127.0.0.1'].join(', ')
const VIEWPORT = { width: 1440, height: 900 }

export const launchBrowser = async () =>
    chromium.launch({ headless: true, args: [`--host-resolver-rules=${RESOLVER_RULES}`, '--ignore-certificate-errors'] })

export const openContext = async (browser: Browser, actor?: ActorName) => {
    const context = await browser.newContext({
        viewport: VIEWPORT,
        ignoreHTTPSErrors: true,
        locale: 'ko-KR',
        timezoneId: 'Asia/Seoul',
        acceptDownloads: true,
    })
    if (actor) await context.addCookies([createBrowserCookie(actor)])
    return context
}

export type { Browser, BrowserContext, Download, Locator, Page }
