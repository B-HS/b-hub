import type { TransactionSQL } from 'bun'
import type { Hub } from './server'

type Collision<T> = {
    /** The table in which the request has to wait for the other transaction. */
    table: string
    /** Locks what the request needs last. */
    first: (transaction: TransactionSQL) => Promise<unknown>
    /** Needs what the request has locked by then. */
    second: (transaction: TransactionSQL) => Promise<unknown>
    send: () => Promise<T>
}

/** Makes the transaction of a request and another one wait for each other, so that the database undoes the one of the request. */
export const collide = async <T>({ sql, waitFor }: Hub, { table, first, second, send }: Collision<T>) => {
    const isWaiting = async () => {
        const [lock] = await sql`
            SELECT 1 FROM performance_schema.data_locks WHERE OBJECT_SCHEMA = DATABASE() AND OBJECT_NAME = ${table} AND LOCK_STATUS = 'WAITING'`
        return lock ? true : undefined
    }
    const countDeadlocks = async () => {
        const [metric] = await sql`SELECT COUNT AS count FROM information_schema.INNODB_METRICS WHERE NAME = 'lock_deadlocks'`
        return Number(metric.count)
    }
    const before = await countDeadlocks()
    const answer = await sql.begin(async (transaction) => {
        // The database gives up the transaction that has changed less, which is the one of the hub.
        await transaction`UPDATE ai_messages SET content = CONCAT(content, '.')`
        await transaction`UPDATE ai_sessions SET title = CONCAT(id, '.')`
        await transaction`UPDATE ai_prompts SET name = CONCAT(name, '.')`
        await first(transaction)
        const sent = send()
        await waitFor(isWaiting)
        await second(transaction)
        return { sent }
    })
    const result = await answer.sent
    if ((await countDeadlocks()) <= before) throw new Error('교착이 나지 않았습니다')
    return result
}
