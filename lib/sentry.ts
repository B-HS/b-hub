import { stripQueryParams } from './error'

type SentryExceptionEvent = { exception?: { values?: { value?: string }[] } }

let sentryInitialized = false

/**
 * Removes bound query parameters from exception messages before an event leaves the process.
 */
export const scrubSentryEvent = <T extends SentryExceptionEvent>(event: T) => ({
    ...event,
    exception: event.exception && {
        ...event.exception,
        values: event.exception.values?.map((exception) => ({ ...exception, value: exception.value && stripQueryParams(exception.value) })),
    },
})

export const initSentry = (dsn: string | undefined) => {
    if (!dsn || sentryInitialized) return
    try {
        const Sentry = require('@sentry/bun')
        Sentry.init({ dsn, tracesSampleRate: 0.1, beforeSend: scrubSentryEvent })
        sentryInitialized = true
    } catch {}
}

export const captureException = (error: unknown) => {
    if (!sentryInitialized) return
    try {
        const Sentry = require('@sentry/bun')
        Sentry.captureException(error)
    } catch {}
}
