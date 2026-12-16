import { createHash } from 'crypto'
import type { z } from 'zod'
import type { SiteTool } from '../../../db/schema'
import { adminSiteLinkResponseSchemas, siteLinkResponseSchemas, type SiteLinkReplaceInput } from '../../../dto/blog/site-link'
import { createAppError } from '../../../lib/error'
import { SITE_LINK_SECTIONS, type SiteLinkSection } from '../../../lib/site-link-section'

const SITE_LINK_SORT_STEP = 10

type SiteLinkRow = Pick<SiteTool, 'id' | 'slug' | 'section' | 'label' | 'href' | 'icon' | 'sortOrder' | 'isHide'>
type VisibleSiteLinkRow = Omit<SiteLinkRow, 'isHide'>
type SiteLinkValues = Pick<SiteLinkRow, 'section' | 'label' | 'href' | 'icon' | 'sortOrder' | 'isHide'>

export type SiteLinkWriteStore = {
    deleteSiteLinks: (ids: number[]) => Promise<void>
    updateSiteLink: (id: number, values: SiteLinkValues & { updatedAt: Date }) => Promise<void>
    insertSiteLinks: (values: (SiteLinkValues & { slug: string; createdAt: Date; updatedAt: Date })[]) => Promise<void>
    listSiteLinks: () => Promise<SiteLinkRow[]>
}

type SiteLinkServiceDb = {
    getVisibleSiteLinks: () => Promise<VisibleSiteLinkRow[]>
    listSiteLinks: () => Promise<SiteLinkRow[]>
    runLockedSiteLinkWrite: <T>(write: (rows: SiteLinkRow[], store: SiteLinkWriteStore) => Promise<T>) => Promise<T>
}

type SiteLinkServiceDeps = {
    db: SiteLinkServiceDb
    now: () => Date
    createSlugSuffix: () => string
}

const parseSectionRows = <T>(rows: { section: string }[], section: SiteLinkSection, schema: z.ZodType<T>) =>
    rows
        .filter((row) => row.section === section)
        .flatMap((row) => {
            const parsed = schema.safeParse(row)
            return parsed.success ? [parsed.data] : []
        })

export const createSiteLinkVersion = (rows: SiteLinkRow[]) => {
    const fingerprint = [...rows]
        .sort((left, right) => left.id - right.id)
        .map((row) => [row.id, row.section, row.label, row.href, row.icon, row.sortOrder, row.isHide])
    return createHash('sha256').update(JSON.stringify(fingerprint)).digest('hex')
}

const toAdminSiteLinks = (rows: SiteLinkRow[]) => ({
    about: parseSectionRows(rows, 'about', adminSiteLinkResponseSchemas.about),
    tools: parseSectionRows(rows, 'tools', adminSiteLinkResponseSchemas.tools),
    version: createSiteLinkVersion(rows),
})

const isSameSiteLink = (row: SiteLinkRow, values: SiteLinkValues) =>
    row.section === values.section &&
    row.label === values.label &&
    row.href === values.href &&
    row.icon === values.icon &&
    row.sortOrder === values.sortOrder &&
    row.isHide === values.isHide

const flattenRequestedLinks = (input: SiteLinkReplaceInput) =>
    SITE_LINK_SECTIONS.flatMap((section) =>
        input[section].map(({ id, label, href, icon, isHide }, index) => ({
            id,
            values: { section, label, href, icon, isHide, sortOrder: (index + 1) * SITE_LINK_SORT_STEP },
        })),
    )

export const createSiteLinkService = (deps: SiteLinkServiceDeps) => ({
    listPublic: async () => {
        const rows = await deps.db.getVisibleSiteLinks()
        return {
            about: parseSectionRows(rows, 'about', siteLinkResponseSchemas.about),
            tools: parseSectionRows(rows, 'tools', siteLinkResponseSchemas.tools),
        }
    },

    getAdmin: async () => toAdminSiteLinks(await deps.db.listSiteLinks()),

    replaceAll: async (input: SiteLinkReplaceInput) => {
        const requested = flattenRequestedLinks(input)
        const requestedIds = requested.flatMap(({ id }) => (id === null ? [] : [id]))
        if (new Set(requestedIds).size !== requestedIds.length) throw createAppError('VALIDATION_ERROR')

        return deps.db.runLockedSiteLinkWrite(async (rows, store) => {
            if (createSiteLinkVersion(rows) !== input.version) throw createAppError('BLOG_SITE_LINK_CONFLICT')
            const rowById = new Map(rows.map((row) => [row.id, row]))
            if (requestedIds.some((id) => !rowById.has(id))) throw createAppError('BLOG_SITE_LINK_CONFLICT')

            const now = deps.now()
            const keptIds = new Set(requestedIds)
            const removedIds = rows.filter((row) => !keptIds.has(row.id)).map((row) => row.id)
            if (removedIds.length > 0) await store.deleteSiteLinks(removedIds)

            for (const { id, values } of requested) {
                const current = id === null ? undefined : rowById.get(id)
                if (!current || isSameSiteLink(current, values)) continue
                await store.updateSiteLink(current.id, { ...values, updatedAt: now })
            }

            const created = requested
                .filter(({ id }) => id === null)
                .map(({ values }) => ({ ...values, slug: `${values.section}-${deps.createSlugSuffix()}`, createdAt: now, updatedAt: now }))
            if (created.length > 0) await store.insertSiteLinks(created)

            return toAdminSiteLinks(await store.listSiteLinks())
        })
    },
})

export type SiteLinkService = ReturnType<typeof createSiteLinkService>
