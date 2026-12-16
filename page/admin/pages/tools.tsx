import { Hono } from 'hono'
import type { Context } from 'hono'
import type { FC } from 'hono/jsx'
import { z } from 'zod'
import { AdminShell, Badge, CsrfField, DataTable, RowAction, type Column } from '../components'
import { flashPath, parseFlash } from '../flash'
import { parseIntOr, truncate } from '../format'
import type { AdminContext, AdminGetSession, AdminSessionUser } from '../guard'
import { requireAdminPage } from '../guard'
import type { AdminDb, SiteToolMoveDirection } from '../db'
import { SITE_TOOL_ICONS } from '../../../lib/site-tool-icon'
import { SITE_LINK_SECTIONS, type SiteLinkSection } from '../../../lib/site-link-section'

type ToolRow = Awaited<ReturnType<AdminDb['listSiteTools']>>[number]
type PageFlash = { kind: 'ok' | 'err'; message: string } | null

const TOOLS_PATH = '/admin/blog/tools'
const SITE_TOOL_SLUG_PATTERN = /^[a-z0-9-]{1,50}$/
const SITE_TOOL_LABEL_MAX_LENGTH = 100
const SITE_TOOL_HREF_MAX_LENGTH = 500
const HTTPS_PROTOCOL = 'https:'
const MAILTO_PROTOCOL = 'mailto:'
const HREF_TRUNCATE_LENGTH = 60
const DEFAULT_SITE_LINK_SECTION: SiteLinkSection = 'tools'

const SITE_TOOL_HREF_PROTOCOLS: Record<SiteLinkSection, readonly string[]> = {
    about: [HTTPS_PROTOCOL, MAILTO_PROTOCOL],
    tools: [HTTPS_PROTOCOL],
}

const isAllowedHref = ({ section, href }: { section: SiteLinkSection; href: string }) => {
    if (!URL.canParse(href)) return false
    const url = new URL(href)
    if (!SITE_TOOL_HREF_PROTOCOLS[section].includes(url.protocol)) return false
    return url.protocol !== MAILTO_PROTOCOL || z.email().safeParse(url.pathname).success
}

const siteToolFormSchema = z
    .object({
        slug: z.string().trim().regex(SITE_TOOL_SLUG_PATTERN),
        section: z.enum(SITE_LINK_SECTIONS),
        label: z.string().trim().min(1).max(SITE_TOOL_LABEL_MAX_LENGTH),
        href: z.string().trim().max(SITE_TOOL_HREF_MAX_LENGTH),
        icon: z.enum(SITE_TOOL_ICONS),
    })
    .refine(isAllowedHref)

type ToolFormBody = { slug?: string; section?: string; label?: string; href?: string; icon?: string }

const ToolFields: FC<{ tool?: ToolRow }> = ({ tool }) => (
    <>
        <div class='field'>
            <label for='tool-slug'>Slug</label>
            <input id='tool-slug' class='input' name='slug' value={tool?.slug ?? ''} pattern='[a-z0-9-]{1,50}' maxlength={50} required />
        </div>
        <div class='field'>
            <label for='tool-section'>Section</label>
            <select id='tool-section' class='select' name='section'>
                {SITE_LINK_SECTIONS.map((section) => (
                    <option key={section} value={section} selected={(tool?.section ?? DEFAULT_SITE_LINK_SECTION) === section}>
                        {section}
                    </option>
                ))}
            </select>
        </div>
        <div class='field field-grow'>
            <label for='tool-label'>Label</label>
            <input id='tool-label' class='input input-block' name='label' value={tool?.label ?? ''} maxlength={SITE_TOOL_LABEL_MAX_LENGTH} required />
        </div>
        <div class='field field-grow'>
            <label for='tool-href'>URL (https, about 은 mailto 가능)</label>
            <input
                id='tool-href'
                class='input input-block'
                name='href'
                type='url'
                value={tool?.href ?? ''}
                placeholder='https://example.com'
                maxlength={SITE_TOOL_HREF_MAX_LENGTH}
                required
            />
        </div>
        <div class='field'>
            <label for='tool-icon'>Icon</label>
            <select id='tool-icon' class='select' name='icon'>
                {SITE_TOOL_ICONS.map((icon) => (
                    <option key={icon} value={icon} selected={tool?.icon === icon}>
                        {icon}
                    </option>
                ))}
            </select>
        </div>
    </>
)

const ToolsPage: FC<{ user: AdminSessionUser; rows: ToolRow[]; flash?: PageFlash }> = ({ user, rows, flash }) => (
    <AdminShell title='Tools' subtitle='블로그 소개(about) · TOOLS 링크 관리' user={user} currentPath={TOOLS_PATH} flash={flash}>
        <div class='card'>
            <h3 class='card-title-sm'>새 툴</h3>
            <form method='post' action={TOOLS_PATH} class='form-inline'>
                <CsrfField />
                <ToolFields />
                <button class='btn' type='submit'>
                    추가
                </button>
            </form>
        </div>
        <DataTable
            rows={rows}
            rowKey={(r) => r.id}
            columns={
                [
                    { key: 'id', header: 'ID', cell: (r) => r.id, className: 'num' },
                    { key: 'section', header: 'Section', cell: (r) => <span class='mono'>{r.section}</span> },
                    { key: 'order', header: 'Order', cell: (r) => r.sortOrder, className: 'num' },
                    { key: 'slug', header: 'Slug', cell: (r) => <span class='mono'>{r.slug}</span> },
                    { key: 'label', header: 'Label', cell: (r) => r.label },
                    {
                        key: 'href',
                        header: 'URL',
                        cell: (r) => <span class='mono'>{truncate(r.href, HREF_TRUNCATE_LENGTH)}</span>,
                        className: 'truncate',
                    },
                    { key: 'icon', header: 'Icon', cell: (r) => <span class='mono'>{r.icon}</span> },
                    {
                        key: 'hidden',
                        header: 'Hidden',
                        cell: (r) => (r.isHide ? <Badge kind='destructive'>hidden</Badge> : <Badge kind='success'>visible</Badge>),
                    },
                    {
                        key: 'actions',
                        header: '',
                        cell: (r) => {
                            const sectionRows = rows.filter((row) => row.section === r.section)
                            return (
                                <div class='row-actions'>
                                    {r.id !== sectionRows[0]?.id && <RowAction action={`${TOOLS_PATH}/${r.id}/up`} label='up' />}
                                    {r.id !== sectionRows[sectionRows.length - 1]?.id && (
                                        <RowAction action={`${TOOLS_PATH}/${r.id}/down`} label='down' />
                                    )}
                                    <a class='btn sm outline' href={`${TOOLS_PATH}/${r.id}/edit`}>
                                        edit
                                    </a>
                                    <RowAction action={`${TOOLS_PATH}/${r.id}/hide`} label={r.isHide ? 'show' : 'hide'} />
                                    <RowAction action={`${TOOLS_PATH}/${r.id}/delete`} label='delete' variant='destructive' />
                                </div>
                            )
                        },
                    },
                ] as Column<ToolRow>[]
            }
        />
    </AdminShell>
)

const ToolEditPage: FC<{ user: AdminSessionUser; tool: ToolRow; flash?: PageFlash }> = ({ user, tool, flash }) => (
    <AdminShell
        title={`Tool #${tool.id}`}
        subtitle={tool.label}
        user={user}
        currentPath={TOOLS_PATH}
        breadcrumbs={[{ href: TOOLS_PATH, label: 'Tools' }, { label: tool.slug }]}
        flash={flash}>
        <div class='card'>
            <h3 class='card-title-sm'>툴 수정</h3>
            <form method='post' action={`${TOOLS_PATH}/${tool.id}/update`} class='form-inline'>
                <CsrfField />
                <ToolFields tool={tool} />
                <button class='btn' type='submit'>
                    저장
                </button>
                <a class='btn outline' href={TOOLS_PATH}>
                    취소
                </a>
            </form>
        </div>
    </AdminShell>
)

export const createToolsRoute = (deps: { getSession: AdminGetSession; adminDb: AdminDb }) => {
    const app = new Hono<AdminContext>()
    app.use('*', requireAdminPage(deps.getSession))

    app.get('/', async (c) => {
        const rows = await deps.adminDb.listSiteTools()
        return c.html(<ToolsPage user={c.get('adminUser')} rows={rows} flash={parseFlash(c)} />)
    })

    app.post('/', async (c) => {
        const parsed = siteToolFormSchema.safeParse(await c.req.parseBody<ToolFormBody>())
        if (!parsed.success) return c.redirect(flashPath(TOOLS_PATH, 'err', 'validation'), 303)
        const result = await deps.adminDb.insertSiteTool(parsed.data)
        if (!result.success) return c.redirect(flashPath(TOOLS_PATH, 'err', result.reason), 303)
        return c.redirect(flashPath(TOOLS_PATH), 303)
    })

    app.get('/:id/edit', async (c) => {
        const id = parseIntOr(c.req.param('id'), 0)
        const tool = id > 0 ? await deps.adminDb.getSiteTool(id) : null
        if (!tool) return c.redirect(flashPath(TOOLS_PATH, 'err', 'not_found'), 303)
        return c.html(<ToolEditPage user={c.get('adminUser')} tool={tool} flash={parseFlash(c)} />)
    })

    app.post('/:id/update', async (c) => {
        const id = parseIntOr(c.req.param('id'), 0)
        if (id <= 0) return c.redirect(flashPath(TOOLS_PATH, 'err', 'not_found'), 303)
        const editPath = `${TOOLS_PATH}/${id}/edit`
        const parsed = siteToolFormSchema.safeParse(await c.req.parseBody<ToolFormBody>())
        if (!parsed.success) return c.redirect(flashPath(editPath, 'err', 'validation'), 303)
        const result = await deps.adminDb.updateSiteTool(id, parsed.data)
        if (!result.success) return c.redirect(flashPath(result.reason === 'conflict' ? editPath : TOOLS_PATH, 'err', result.reason), 303)
        return c.redirect(flashPath(TOOLS_PATH), 303)
    })

    const handleToolAction = (run: (id: number) => Promise<unknown>) => async (c: Context<AdminContext>) => {
        const id = parseIntOr(c.req.param('id'), 0)
        if (id > 0) await run(id)
        return c.redirect(flashPath(TOOLS_PATH), 303)
    }
    const createMoveHandler = (direction: SiteToolMoveDirection) => handleToolAction((id) => deps.adminDb.moveSiteTool(id, direction))

    app.post('/:id/up', createMoveHandler('up'))
    app.post('/:id/down', createMoveHandler('down'))
    app.post(
        '/:id/hide',
        handleToolAction((id) => deps.adminDb.toggleSiteToolHide(id)),
    )
    app.post(
        '/:id/delete',
        handleToolAction((id) => deps.adminDb.deleteSiteTool(id)),
    )

    return app
}
