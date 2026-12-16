import { describe, expect, test } from 'bun:test'
import { initSentry, captureException, scrubSentryEvent } from '../../lib/sentry'

describe('initSentry', () => {
    test('DSN이 없으면 에러 없이 실행된다', () => {
        expect(() => initSentry(undefined)).not.toThrow()
    })

    test('DSN이 빈 문자열이면 에러 없이 실행된다', () => {
        expect(() => initSentry('')).not.toThrow()
    })

    test('잘못된 DSN이어도 에러를 던지지 않는다', () => {
        expect(() => initSentry('invalid-dsn')).not.toThrow()
    })
})

describe('scrubSentryEvent', () => {
    test('예외 메시지의 쿼리 바인딩 값(params)을 지우고 나머지 필드는 그대로 둔다', () => {
        const event = {
            event_id: 'e1',
            exception: { values: [{ type: 'DrizzleQueryError', value: 'Failed query: select 1\nparams: 비공개 본문' }, { type: 'Error' }] },
        }

        expect(scrubSentryEvent(event)).toEqual({
            event_id: 'e1',
            exception: {
                values: [
                    { type: 'DrizzleQueryError', value: 'Failed query: select 1' },
                    { type: 'Error', value: undefined },
                ],
            },
        })
    })

    test('예외가 없는 이벤트는 그대로다', () => {
        expect(scrubSentryEvent({ event_id: 'e2' })).toEqual({ event_id: 'e2', exception: undefined })
    })
})

describe('captureException', () => {
    test('초기화 전이어도 에러를 던지지 않는다', () => {
        expect(() => captureException(new Error('test'))).not.toThrow()
    })

    test('문자열 에러도 처리한다', () => {
        expect(() => captureException('string error')).not.toThrow()
    })
})

describe('initSentry 재호출', () => {
    test('여러 번 호출해도 에러를 던지지 않는다', () => {
        expect(() => {
            initSentry(undefined)
            initSentry('invalid-dsn')
            initSentry(undefined)
        }).not.toThrow()
    })
})

describe('부트스트랩 배선', () => {
    test('index.ts가 compose() 이전에 initSentry(getEnv().SENTRY_DSN)를 호출한다', async () => {
        const source = await Bun.file(new URL('../../index.ts', import.meta.url)).text()
        const initIndex = source.indexOf('initSentry(getEnv().SENTRY_DSN)')
        const composeIndex = source.indexOf('compose()')

        expect(initIndex).toBeGreaterThan(-1)
        expect(composeIndex).toBeGreaterThan(-1)
        expect(initIndex).toBeLessThan(composeIndex)
    })
})
