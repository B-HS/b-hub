import { expect, test } from 'bun:test'
import { mkdtemp } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createSqliteReader, runSqlite } from './sqlite'

test('SQLite 의 행을 읽고 다른 접속의 쓰기를 알아차린다', async () => {
    const path = join(await mkdtemp(join(tmpdir(), 'compare-sqlite-')), 'test.db')
    runSqlite(path, ['CREATE TABLE item (id TEXT, count INTEGER)', "INSERT INTO item VALUES ('a', 5)"])
    const reader = createSqliteReader(path)
    expect(await reader.readTables()).toEqual(new Map([['item', ['{"id":"a","count":5}']]]))
    const before = await reader.readActivity()
    expect(await reader.readActivity()).toBe(before)
    runSqlite(path, ["INSERT INTO item VALUES ('b', NULL)"])
    expect(await reader.readActivity()).not.toBe(before)
    expect((await reader.readTables()).get('item')).toHaveLength(2)
    await reader.close()
})
