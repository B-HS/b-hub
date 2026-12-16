import { describe, expect, test } from 'bun:test'
import { createAppError, describeAppError, describeThrownError, isAppError, getStatusCode, stripQueryParams } from '../../lib/error'
import { ERROR_CODE } from '../../lib/error-code'
import { ERROR_MESSAGE } from '../../lib/error-message'

describe('describeAppError', () => {
    test('details.detail 이 있으면 메시지 뒤에 괄호로 붙인다', () => {
        expect(describeAppError(createAppError('WEATHER_KMA_API_ERROR', { detail: 'HTTP 403' }))).toBe(
            `${ERROR_MESSAGE.WEATHER_KMA_API_ERROR} (HTTP 403)`,
        )
    })

    test('details.message 도 사유로 쓴다', () => {
        expect(describeAppError(createAppError('MAIL_PROVIDER_ERROR', { message: 'Failed query' }))).toBe(
            `${ERROR_MESSAGE.MAIL_PROVIDER_ERROR} (Failed query)`,
        )
    })

    test('문자열 사유가 없으면 메시지만 돌려준다', () => {
        expect(describeAppError(createAppError('NOT_FOUND'))).toBe(ERROR_MESSAGE.NOT_FOUND)
        expect(describeAppError(createAppError('NOT_FOUND', { status: 404 }))).toBe(ERROR_MESSAGE.NOT_FOUND)
    })
})

describe('describeThrownError', () => {
    test('cause 가 있으면 cause 메시지를 앞에 둔다', () => {
        const wrapped = new Error('Failed query: delete from mail_messages', { cause: new Error('Lock wait timeout exceeded') })
        expect(describeThrownError(wrapped)).toBe('Lock wait timeout exceeded: Failed query: delete from mail_messages')
    })

    test('cause 가 없으면 메시지만 돌려주고, Error 가 아니면 Unknown error 다', () => {
        expect(describeThrownError(new Error('plain'))).toBe('plain')
        expect(describeThrownError('text')).toBe('Unknown error')
    })

    test('DrizzleQueryError 의 바인딩 값(params)은 빼고 실패한 SQL 과 원인만 남긴다', () => {
        const wrapped = new Error('Failed query: update `post_drafts` set `title` = ?\nparams: 비공개 제목,비공개 본문', {
            cause: new Error('Lock wait timeout exceeded'),
        })
        expect(describeThrownError(wrapped)).toBe('Lock wait timeout exceeded: Failed query: update `post_drafts` set `title` = ?')
    })
})

describe('stripQueryParams', () => {
    test('"\\nparams: " 뒤를 지우고 없으면 그대로 둔다', () => {
        expect(stripQueryParams('Failed query: select 1\nparams: secret')).toBe('Failed query: select 1')
        expect(stripQueryParams('Failed query: select 1')).toBe('Failed query: select 1')
    })

    test('AppError 의 사유에 실린 params 도 로그 설명에서 뺀다', () => {
        const error = createAppError('MAIL_PROVIDER_ERROR', { message: 'Failed query: insert\nparams: secret' })
        expect(describeAppError(error)).toBe(`${ERROR_MESSAGE.MAIL_PROVIDER_ERROR} (Failed query: insert)`)
    })
})

describe('createAppError', () => {
    test('에러 코드로 AppError를 생성한다', () => {
        const error = createAppError('NOT_FOUND')
        expect(error.code).toBe('NOT_FOUND')
        expect(error.message).toBe(ERROR_MESSAGE.NOT_FOUND)
        expect(error.statusCode).toBe(404)
        expect(error.details).toBeUndefined()
    })

    test('details를 포함한 에러를 생성한다', () => {
        const error = createAppError('VALIDATION_ERROR', { field: 'email' })
        expect(error.details).toEqual({ field: 'email' })
        expect(error.statusCode).toBe(400)
    })

    test('모든 에러 코드에 대해 정상적으로 생성된다', () => {
        for (const code of Object.values(ERROR_CODE)) {
            const error = createAppError(code)
            expect(error.code).toBe(code)
            expect(error.message).toBeTruthy()
            expect(error.statusCode).toBeGreaterThanOrEqual(400)
            expect(error.statusCode).toBeLessThanOrEqual(599)
        }
    })
})

describe('getStatusCode', () => {
    test('공통 에러 코드의 상태코드를 반환한다', () => {
        expect(getStatusCode('VALIDATION_ERROR')).toBe(400)
        expect(getStatusCode('UNAUTHORIZED')).toBe(401)
        expect(getStatusCode('FORBIDDEN')).toBe(403)
        expect(getStatusCode('NOT_FOUND')).toBe(404)
        expect(getStatusCode('RATE_LIMIT_EXCEEDED')).toBe(429)
        expect(getStatusCode('INTERNAL_ERROR')).toBe(500)
        expect(getStatusCode('EXTERNAL_API_ERROR')).toBe(502)
    })

    test('도메인 에러 코드의 상태코드를 반환한다', () => {
        expect(getStatusCode('BLOG_POST_NOT_FOUND')).toBe(404)
        expect(getStatusCode('BLOG_COMMENT_NOT_FOUND')).toBe(404)
        expect(getStatusCode('BLOG_IMAGE_TOO_LARGE')).toBe(413)
        expect(getStatusCode('WEATHER_INVALID_GRID')).toBe(400)
    })
})

describe('isAppError', () => {
    test('AppError 객체를 올바르게 판별한다', () => {
        const error = createAppError('NOT_FOUND')
        expect(isAppError(error)).toBe(true)
    })

    test('일반 Error 객체는 false를 반환한다', () => {
        expect(isAppError(new Error('test'))).toBe(false)
    })

    test('null, undefined, 문자열은 false를 반환한다', () => {
        expect(isAppError(null)).toBe(false)
        expect(isAppError(undefined)).toBe(false)
        expect(isAppError('error')).toBe(false)
    })

    test('구조만 맞으면 true를 반환한다', () => {
        expect(isAppError({ code: 'X', message: 'x', statusCode: 400 })).toBe(true)
    })

    test('부분적인 AppError 객체를 거부한다', () => {
        expect(isAppError({ code: 'X', message: 'x' })).toBe(false)
        expect(isAppError({ code: 'X', statusCode: 400 })).toBe(false)
        expect(isAppError({ message: 'x', statusCode: 400 })).toBe(false)
    })
})

describe('STATUS_MAP 커버리지', () => {
    test('모든 ERROR_CODE에 대해 getStatusCode가 유효한 HTTP 상태를 반환한다', () => {
        for (const code of Object.values(ERROR_CODE)) {
            const status = getStatusCode(code)
            expect(status).toBeGreaterThanOrEqual(400)
            expect(status).toBeLessThanOrEqual(599)
        }
    })
})
