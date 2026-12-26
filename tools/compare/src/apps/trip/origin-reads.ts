import { resolve } from 'node:path'

/** What the pages of the original read from the database themselves. Each of these answers like the address of the new hub that replaces it. */
type Loaded = Record<string, (...input: unknown[]) => Promise<any>>
type Viewer = { id: string; isAdmin?: boolean } | null

const load = async (file: string): Promise<Loaded> => import(resolve(process.cwd(), 'src/entities/trip', file))
const succeed = (data: unknown) => ({ success: true, data })
const refuse = (message: string) => ({ success: false, error: { code: 'NOT_FOUND', message, status: 404 } })

const POSTS = 'community/post.repository.ts'
const PROFILES = 'profile/profile.repository.ts'
const TRIPS = 'trip/trip-explore.repository.ts'
const HOUR_MS = 60 * 60 * 1000

/** Whoever signs in accepts these. The function of the original has no envelope. */
export const acceptInvites = async (userId: string) => succeed(await (await load('auth/accept-invites.ts')).acceptPendingInvitesForUser?.(userId))

export const readBoards = async (count: number | null, viewerId: string | null) => {
    const { findBoards, findLatestPostsByBoard } = await load(POSTS)
    const boards = await findBoards?.()
    if (count === null) return succeed(boards)
    return succeed(
        await Promise.all(
            boards.map(async (board: { key: string }) => ({ ...board, posts: await findLatestPostsByBoard?.(board.key, count, viewerId) })),
        ),
    )
}

export const readBoard = async (key: string) => {
    const board = await (await load(POSTS)).findBoardByKey?.(key)
    return board ? succeed(board) : refuse('error.boardNotFound')
}

export const readPosts = async (boardKey: string, search: Record<string, unknown>, viewerId: string | null) => {
    const { postSearchSchema } = await import(resolve(process.cwd(), 'src/entities/trip/community/community.validate.ts'))
    return succeed(await (await load(POSTS)).findPostPage?.({ boardKey, ...postSearchSchema.parse(search), viewerId }))
}

export const readPost = async (id: string, viewerId: string | null) => {
    const post = await (await load(POSTS)).findPostDetail?.(id, viewerId)
    return post ? succeed(post) : refuse('error.postNotFound')
}

export const viewPost = async (id: string) => {
    await (await load(POSTS)).incrementPostView?.(id)
    return succeed({ id })
}

export const readHome = async (viewerId: string | null) => {
    const [{ findLatestPosts }, { findPublicTripsForHome, findRecentPublicTrips }] = await Promise.all([load(POSTS), load(TRIPS)])
    if (viewerId === null) return succeed({ recent: await findRecentPublicTrips?.(6), posts: await findLatestPosts?.(6) })
    const today = new Date(Date.now() + 9 * HOUR_MS).toISOString().slice(0, 10)
    const trips = await findPublicTripsForHome?.(today)
    const [posts, reviews] = await Promise.all([findLatestPosts?.(8, undefined, viewerId), findLatestPosts?.(4, 'review', viewerId)])
    return succeed({ ...trips, posts, reviews })
}

export const readSitemap = async () => {
    const [posts, trips, profiles] = await Promise.all([load(POSTS), load(TRIPS), load(PROFILES)])
    const boards = await posts.findBoards?.()
    return succeed({
        boards: boards.map(({ key, createdAt }: Record<string, unknown>) => ({ key, createdAt })),
        trips: await trips.findPublicTripsForSitemap?.(),
        posts: await posts.findPublicPostsForSitemap?.(),
        profiles: await profiles.findPublicProfilesForSitemap?.(),
    })
}

export const readProfile = async (username: string, viewer: Viewer) => {
    const [{ findProfileByUsername, findIsUserBanned }, { findBlockedIdsForUser }] = await Promise.all([
        load(PROFILES),
        load('community/block.repository.ts'),
    ])
    const profile = await findProfileByUsername?.(username)
    if (!profile) return refuse('error.profileNotFound')
    const isBlocked = viewer !== null && (await findBlockedIdsForUser?.(viewer.id)).includes(profile.id)
    return succeed({ ...profile, isBlocked, ...(viewer?.isAdmin ? { isBanned: await findIsUserBanned?.(profile.id) } : {}) })
}

export const readProfileTab = async (username: string, tab: 'posts' | 'trips' | 'liked-trips', page: number, viewerId: string | null) => {
    const profiles = await load(PROFILES)
    const profile = await profiles.findProfileByUsername?.(username)
    if (!profile) return refuse('error.profileNotFound')
    if (tab === 'posts') return succeed(await (await load(POSTS)).findPostsByAuthor?.(profile.id, page, viewerId))
    return succeed(await (tab === 'trips' ? profiles.findPublicTripsByOwner : profiles.findLikedTrips)?.(profile.id, page))
}

export const readSettings = async (userId: string) => succeed(await (await load(PROFILES)).findProfileSettings?.(userId))

export const readBlocks = async (userId: string) => succeed(await (await load('community/block.repository.ts')).findBlockedUsersForUser?.(userId))
