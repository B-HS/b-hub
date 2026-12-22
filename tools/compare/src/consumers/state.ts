/** What the pretended browser of a consumer knows. Shared with the modules that replace those of Next.js and React. */
export const browser = { apiUrl: '', origin: '', cookie: '', hookStates: [] as unknown[] }

export const readCookies = () =>
    browser.cookie
        .split('; ')
        .filter(Boolean)
        .map((pair) => ({ name: pair.slice(0, pair.indexOf('=')), value: pair.slice(pair.indexOf('=') + 1) }))
