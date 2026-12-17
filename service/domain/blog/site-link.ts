import { createHash } from 'crypto'
import type { z } from 'zod'
import type { SiteTool } from '../../../db/schema'
import { adminSiteLinkResponseSchemas, siteLinkResponseSchemas, type SiteLinkReplaceInput } from '../../../dto/blog/site-link'
import { createAppError } from '../../../lib/error'
import { SITE_LINK_SECTIONS, type SiteLinkSection } from '../../../lib/site-link-section'

const SITE_LINK_SORT_STEP = 10

export type SiteLinkRow = Pick<SiteTool, 'id' | 'slug' | 'section' | 'label' | 'href' | 'icon' | 'sortOrder' | 'isHide'>
export type VisibleSiteLinkRow = Omit<SiteLinkRow, 'isHide'>
type SiteLinkValues = Pick<SiteLinkRow, 'section' | 'label' | 'href' | 'icon' | 'sortOrder' | 'isHide'>
type SiteLinkSectionsInput = Pick<SiteLinkReplaceInput, SiteLinkSection>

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

export type SiteLinkWriteDeps = {
    now: () => Date
    createSlugSuffix: () => string
}

type SiteLinkServiceDeps = SiteLinkWriteDeps & {
    db: SiteLinkServiceDb
}

const parseSectionRows = <T>(rows: { section: string }[], section: SiteLinkSection, schema: z.ZodType<T>) =>
    rows
        .filter((row) => row.section === section)
        .flatMap((row) => {
            const parsed = schema.safeParse(row)
            return parsed.success ? [parsed.data] : []
        })

export const createSiteLinkFingerprint = (rows: SiteLinkRow[]) =>
    [...rows].sort((left, right) => left.id - right.id).map((row) => [row.id, row.section, row.label, row.href, row.icon, row.sortOrder, row.isHide])

export const createSiteLinkVersion = (rows: SiteLinkRow[]) =>
    createHash('sha256')
        .update(JSON.stringify(createSiteLinkFingerprint(rows)))
        .digest('hex')

export const toPublicSiteLinks = (rows: VisibleSiteLinkRow[]) => ({
    about: parseSectionRows(rows, 'about', siteLinkResponseSchemas.about),
    tools: parseSectionRows(rows, 'tools', siteLinkResponseSchemas.tools),
})

export const toAdminSiteLinkSections = (rows: SiteLinkRow[]) => ({
    about: parseSectionRows(rows, 'about', adminSiteLinkResponseSchemas.about),
    tools: parseSectionRows(rows, 'tools', adminSiteLinkResponseSchemas.tools),
})

const toAdminSiteLinks = (rows: SiteLinkRow[]) => ({
    ...toAdminSiteLinkSections(rows),
    version: createSiteLinkVersion(rows),
})

const isSameSiteLink = (row: SiteLinkRow, values: SiteLinkValues) =>
    row.section === values.section &&
    row.label === values.label &&
    row.href === values.href &&
    row.icon === values.icon &&
    row.sortOrder === values.sortOrder &&
    row.isHide === values.isHide

export const parseSiteLinkRequest = (input: SiteLinkSectionsInput) => {
    const requested = SITE_LINK_SECTIONS.flatMap((section) =>
        input[section].map(({ id, label, href, icon, isHide }, index) => ({
            id,
            values: { section, label, href, icon, isHide, sortOrder: (index + 1) * SITE_LINK_SORT_STEP },
        })),
    )
    const requestedIds = requested.flatMap(({ id }) => (id === null ? [] : [id]))
    if (new Set(requestedIds).size !== requestedIds.length) throw createAppError('VALIDATION_ERROR')
    return requested
}

export const planSiteLinkWrite = (rows: SiteLinkRow[], requested: ReturnType<typeof parseSiteLinkRequest>) => {
    const rowById = new Map(rows.map((row) => [row.id, row]))
    const keptIds = new Set(requested.flatMap(({ id }) => (id === null ? [] : [id])))
    if ([...keptIds].some((id) => !rowById.has(id))) throw createAppError('BLOG_SITE_LINK_CONFLICT')

    return {
        removedIds: rows.filter((row) => !keptIds.has(row.id)).map((row) => row.id),
        changed: requested.flatMap(({ id, values }) => {
            const current = id === null ? undefined : rowById.get(id)
            return current && !isSameSiteLink(current, values) ? [{ id: current.id, values }] : []
        }),
        created: requested.filter(({ id }) => id === null).map(({ values }) => values),
    }
}

export const applySiteLinkWrite = async (plan: ReturnType<typeof planSiteLinkWrite>, store: SiteLinkWriteStore, deps: SiteLinkWriteDeps) => {
    const now = deps.now()
    if (plan.removedIds.length > 0) await store.deleteSiteLinks(plan.removedIds)
    for (const { id, values } of plan.changed) await store.updateSiteLink(id, { ...values, updatedAt: now })

    const created = plan.created.map((values) => ({
        ...values,
        slug: `${values.section}-${deps.createSlugSuffix()}`,
        createdAt: now,
        updatedAt: now,
    }))
    if (created.length > 0) await store.insertSiteLinks(created)
}

export const createSiteLinkService = (deps: SiteLinkServiceDeps) => ({
    listPublic: async () => toPublicSiteLinks(await deps.db.getVisibleSiteLinks()),

    getAdmin: async () => toAdminSiteLinks(await deps.db.listSiteLinks()),

    replaceAll: async (input: SiteLinkReplaceInput) => {
        const requested = parseSiteLinkRequest(input)

        return deps.db.runLockedSiteLinkWrite(async (rows, store) => {
            if (createSiteLinkVersion(rows) !== input.version) throw createAppError('BLOG_SITE_LINK_CONFLICT')
            await applySiteLinkWrite(planSiteLinkWrite(rows, requested), store, deps)
            return toAdminSiteLinks(await store.listSiteLinks())
        })
    },
})

export type SiteLinkService = ReturnType<typeof createSiteLinkService>
