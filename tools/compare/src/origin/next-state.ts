import { AsyncLocalStorage } from 'node:async_hooks'
import type { SetCookieInput } from './next-modules'

/** The request that is being answered, and what the original wants to do besides the answer itself. */
export type NextState = {
    request: Request
    setCookies: SetCookieInput[]
    tasks: Promise<unknown>[]
}

export const nextState = new AsyncLocalStorage<NextState>()

export const getNextState = () => {
    const state = nextState.getStore()
    if (!state) throw new Error('요청 밖에서는 쓸 수 없습니다')
    return state
}
