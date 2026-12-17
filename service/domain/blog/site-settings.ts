import { createHash } from 'crypto'
import type { SiteProfileRow } from '../../../db/schema'
import type { SiteProfile, SiteSettingsReplaceInput } from '../../../dto/blog/site-settings'
import { createAppError } from '../../../lib/error'
import {
    applySiteLinkWrite,
    createSiteLinkFingerprint,
    parseSiteLinkRequest,
    planSiteLinkWrite,
    toAdminSiteLinkSections,
    toPublicSiteLinks,
    type SiteLinkRow,
    type SiteLinkWriteDeps,
    type SiteLinkWriteStore,
    type VisibleSiteLinkRow,
} from './site-link'

export const SITE_PROFILE_ID = 1

export type SiteProfileValues = Omit<SiteProfileRow, 'id' | 'createdAt' | 'updatedAt'>

export type SiteSettingsWriteStore = SiteLinkWriteStore & {
    getSiteProfile: () => Promise<SiteProfileValues | null>
    insertSiteProfile: (values: SiteProfileValues & { id: number; createdAt: Date; updatedAt: Date }) => Promise<void>
    updateSiteProfile: (values: SiteProfileValues & { updatedAt: Date }) => Promise<void>
}

type SiteSettingsServiceDb = {
    getSiteProfile: () => Promise<SiteProfileValues | null>
    getVisibleSiteLinks: () => Promise<VisibleSiteLinkRow[]>
    listSiteLinks: () => Promise<SiteLinkRow[]>
    runLockedSiteSettingsWrite: <T>(
        write: (locked: { profile: SiteProfileValues | null; links: SiteLinkRow[] }, store: SiteSettingsWriteStore) => Promise<T>,
    ) => Promise<T>
}

type SiteSettingsServiceDeps = SiteLinkWriteDeps & {
    db: SiteSettingsServiceDb
}

const toSiteProfile = (profile: SiteProfileValues | null): SiteProfile | null =>
    profile && {
        name: profile.name,
        handle: profile.handle,
        roleLabel: profile.roleLabel,
        tagline: profile.tagline,
        logBio: profile.logBio,
        startedOn: profile.startedOn,
        location: profile.location,
    }

const isSameSiteProfile = (current: SiteProfileValues, next: SiteProfile) =>
    current.name === next.name &&
    current.handle === next.handle &&
    current.roleLabel === next.roleLabel &&
    current.tagline === next.tagline &&
    current.logBio === next.logBio &&
    current.startedOn === next.startedOn &&
    current.location === next.location

const writeSiteProfile = async (current: SiteProfileValues | null, next: SiteProfile, store: SiteSettingsWriteStore, now: Date) => {
    if (!current) return store.insertSiteProfile({ ...next, id: SITE_PROFILE_ID, createdAt: now, updatedAt: now })
    if (isSameSiteProfile(current, next)) return
    return store.updateSiteProfile({ ...next, updatedAt: now })
}

export const createSiteSettingsVersion = (profile: SiteProfileValues | null, links: SiteLinkRow[]) => {
    const current = toSiteProfile(profile)
    const profileFingerprint = current && [
        current.name,
        current.handle,
        current.roleLabel,
        current.tagline,
        current.logBio,
        current.startedOn,
        current.location,
    ]
    return createHash('sha256')
        .update(JSON.stringify([profileFingerprint, createSiteLinkFingerprint(links)]))
        .digest('hex')
}

const toAdminSiteSettings = (profile: SiteProfileValues | null, links: SiteLinkRow[]) => ({
    version: createSiteSettingsVersion(profile, links),
    profile: toSiteProfile(profile),
    ...toAdminSiteLinkSections(links),
})

export const createSiteSettingsService = (deps: SiteSettingsServiceDeps) => ({
    getPublic: async () => {
        const [profile, links] = await Promise.all([deps.db.getSiteProfile(), deps.db.getVisibleSiteLinks()])
        return { profile: toSiteProfile(profile), ...toPublicSiteLinks(links) }
    },

    getAdmin: async () => {
        const [profile, links] = await Promise.all([deps.db.getSiteProfile(), deps.db.listSiteLinks()])
        return toAdminSiteSettings(profile, links)
    },

    replaceAll: async (input: SiteSettingsReplaceInput) => {
        const requested = parseSiteLinkRequest(input)

        return deps.db.runLockedSiteSettingsWrite(async (locked, store) => {
            if (createSiteSettingsVersion(locked.profile, locked.links) !== input.version) throw createAppError('BLOG_SITE_LINK_CONFLICT')
            const linkPlan = planSiteLinkWrite(locked.links, requested)

            await writeSiteProfile(locked.profile, input.profile, store, deps.now())
            await applySiteLinkWrite(linkPlan, store, deps)

            const profile = await store.getSiteProfile()
            return toAdminSiteSettings(profile, await store.listSiteLinks())
        })
    },
})

export type SiteSettingsService = ReturnType<typeof createSiteSettingsService>
