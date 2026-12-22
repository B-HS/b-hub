import type { ActorName } from './sign-in'

export const API_URL = 'https://api.gumyo.net'
export const UPLOAD_URL = 'https://upload.gumyo.net'
export const IMAGE_HOST = 'blogimg.gumyo.net'

type App = { directory: string; host: string; port: number; environment: Record<string, string> }

/** The addresses are those of production. Only the resolver of the test browser and of the servers sends them to this machine. */
export const APPS = {
    bblog: { directory: 'bblog', host: 'blog.gumyo.net', port: 19401, environment: { NEXT_PUBLIC_API_URL: API_URL } },
    storage: {
        directory: 'Storage',
        host: 'storage.gumyo.net',
        port: 19402,
        environment: { NEXT_PUBLIC_API_BASE_URL: API_URL, NEXT_PUBLIC_UPLOAD_SERVER_URL: UPLOAD_URL },
    },
    calendar: { directory: 'Calendar', host: 'calendar.gumyo.net', port: 19403, environment: { NEXT_PUBLIC_API_URL: API_URL, API_URL } },
    mail: { directory: 'mail', host: 'mail.gumyo.net', port: 19404, environment: { NEXT_PUBLIC_API_BASE_URL: API_URL } },
} as const satisfies Record<string, App>

export type AppName = keyof typeof APPS
export const APP_NAMES: AppName[] = ['bblog', 'storage', 'calendar', 'mail']
export const isAppName = (name: string): name is AppName => name in APPS
export const getAppUrl = (name: AppName) => `https://${APPS[name].host}`

export type { ActorName }
