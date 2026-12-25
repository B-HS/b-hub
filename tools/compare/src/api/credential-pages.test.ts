import { expect, test } from 'bun:test'
import { SPOTIFY_UPSTREAM } from '../cases/spotify'
import { createCsrfToken } from '../page-requests'
import { useHub } from './server'

const getHub = useHub({ upstream: SPOTIFY_UPSTREAM })

/** Sends a form of the pages that the hub draws itself. */
const submit = async (path: string, fields: Record<string, string> = {}) => {
    const { status, headers, cookies } = await getHub().request(`/manage${path}`, {
        method: 'POST',
        actor: 'user',
        headers: { 'content-type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams({ _csrf: createCsrfToken('user'), ...fields }).toString(),
    })
    expect(status).toBe(303)
    const secret = cookies
        .find((cookie) => cookie.startsWith('hub_reveal='))
        ?.slice('hub_reveal='.length)
        .split(';')[0]
    return { location: headers.get('location') ?? '', secret }
}

test('발급한 원문을 화면에서 한 번 보여 준다', async () => {
    const weather = await submit('/weather/keys', { name: '새 키' })
    const spotify = await submit('/spotify/keys', { spotifyAccountId: '1', name: '새 키' })
    const widget = await submit('/spotify/widget-tokens', { spotifyAccountId: '1' })
    const statuses = await Promise.all([
        getHub().request('/api/weather/locations/convert?gridX=60&gridY=127', { headers: { 'x-weather-key': weather.secret ?? '' } }),
        getHub().request('/api/spotify/now-playing', { headers: { 'x-spotify-key': spotify.secret ?? '' } }),
        getHub().request(`/api/spotify/playing/${widget.secret}`),
    ])
    expect(statuses.map(({ status }) => status)).toEqual([200, 200, 200])
})

test('본인 것이 아니면 바꾸지 못했다고 알린다', async () => {
    const before = await getHub().readTables()
    for (const path of ['/weather/keys/1/delete', '/spotify/keys/3/delete', '/spotify/widget-tokens/2/delete', '/spotify/widget-tokens/2/toggle'])
        expect([path, (await submit(path, { isActive: 'false' })).location]).toEqual([path, expect.stringContaining('flash=err&code=not_found')])
    expect(await getHub().readTables()).toEqual(before)
})

test('계정 화면에서 비운 이름은 전처럼 그대로 둔다', async () => {
    const readName = async () => {
        const [row]: { display_name: string | null }[] = await getHub().sql`SELECT display_name FROM spotify_accounts WHERE id = 1`
        return row?.display_name
    }
    expect((await submit('/spotify/accounts/1/update', { displayName: '', isActive: 'true' })).location).toContain('flash=ok')
    expect(await readName()).toBe('듣는 사람')
    await submit('/spotify/accounts/1/update', { displayName: ' 새 이름 ', isActive: 'true' })
    expect(await readName()).toBe('새 이름')
})

test('화면에서도 정해진 개수까지만 만든다', async () => {
    const create = async () => submit('/weather/keys', { name: '여러 개' })
    for (let made = 0; made < 20; made += 1) await create()
    const refused = await create()
    expect([refused.secret, refused.location]).toEqual([undefined, expect.stringContaining('flash=err')])
})
