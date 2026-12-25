/** Lets a test change something while the hub waits for an external service. */
export const createGate = () => {
    const state: { hold?: () => Promise<void> } = {}

    /** Sends a request, and acts as soon as it has reached a fixture with this gate. Only that one request is held. */
    const whileHeld = async <T>(send: () => Promise<T>, act: () => Promise<unknown>) => {
        const arrival = Promise.withResolvers<void>()
        const release = Promise.withResolvers<void>()
        state.hold = async () => {
            state.hold = undefined
            arrival.resolve()
            await release.promise
        }
        const answer = send()
        try {
            await Promise.race([
                arrival.promise,
                answer.then(() => {
                    throw new Error('요청이 외부 서버에 닿지 않았습니다')
                }),
            ])
            await act()
        } finally {
            state.hold = undefined
            release.resolve()
        }
        return answer
    }

    return { hold: async () => state.hold?.(), whileHeld }
}
