export const API_URL = 'https://api.gumyo.net'
export const UPLOAD_URL = 'https://upload.gumyo.net'
export const IMAGE_HOST = 'blogimg.gumyo.net'
const MONOREPO = 'gumyo.net'
/** The plain form of a key in the seed data. */
const WEATHER_KEY = 'weather-key-active'

type App = {
    directory: string
    host: string
    port: number
    environment: Record<string, string>
    /** The part of a repository with several packages that is served. */
    workspace?: string
    /** Commands that run before the build, from the top of the repository. */
    preparations?: string[][]
    /** The bundle of an app that is a function instead of a Next.js server. */
    bundle?: string
}

/** The addresses are those of production. Only the resolver of the test browser and of the servers sends them to this machine. */
export const APPS = {
    bblog: { directory: MONOREPO, workspace: 'apps/blog', host: 'blog.gumyo.net', port: 19401, environment: { NEXT_PUBLIC_API_URL: API_URL } },
    storage: {
        directory: MONOREPO,
        workspace: 'apps/storage',
        host: 'storage.gumyo.net',
        port: 19402,
        environment: { NEXT_PUBLIC_API_BASE_URL: API_URL, NEXT_PUBLIC_UPLOAD_SERVER_URL: UPLOAD_URL },
    },
    calendar: {
        directory: MONOREPO,
        workspace: 'apps/calendar',
        host: 'calendar.gumyo.net',
        port: 19403,
        environment: { NEXT_PUBLIC_API_URL: API_URL, API_URL },
    },
    mail: { directory: 'mail', host: 'mail.gumyo.net', port: 19404, environment: { NEXT_PUBLIC_API_BASE_URL: API_URL } },
    resume: { directory: MONOREPO, workspace: 'apps/resume', host: 'resume.gumyo.net', port: 19406, environment: { NEXT_PUBLIC_API_URL: API_URL } },
    rirekisyo: {
        directory: 'Rirekisyo',
        host: 'rirekisyo.gumyo.net',
        port: 19407,
        environment: { NEXT_PUBLIC_API_URL: `${API_URL}/api`, NEXT_PUBLIC_AUTH_URL: API_URL },
    },
    weather: {
        directory: 'weather',
        host: 'weather.gumyo.net',
        port: 19408,
        environment: { WEATHER_API_BASE_URL: `${API_URL}/api`, WEATHER_API_KEY: WEATHER_KEY },
        preparations: [['bun', '--no-env-file', 'run', 'build']],
        bundle: 'api/weather.js',
    },
    banga: {
        directory: 'Banga',
        host: 'banga.gumyo.net',
        port: 19409,
        environment: {},
        workspace: 'app/www',
        preparations: [['bun', '--no-env-file', 'run', '--filter', 'banga', 'build']],
    },
} as const satisfies Record<string, App>

export type AppName = keyof typeof APPS
export const APP_NAMES: AppName[] = ['bblog', 'storage', 'calendar', 'mail', 'resume', 'rirekisyo', 'weather', 'banga']
export const isAppName = (name: string): name is AppName => name in APPS
export const getApp = (name: AppName): App => APPS[name]
export const getAppUrl = (name: AppName) => `https://${APPS[name].host}`
