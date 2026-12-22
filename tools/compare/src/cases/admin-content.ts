import { openPage, submitForm } from '../page-requests'
import type { CompareCase, CompareSuite } from '../types'

const open = (path: string, extra: Partial<CompareCase> = {}) => openPage(`열기 ${path}`, `/admin${path}`, 'admin', extra)
const submit = (path: string, fields: Record<string, string> = {}, extra: Partial<CompareCase> = {}) =>
    submitForm(`보내기 ${path} ${JSON.stringify(fields)}`, `/admin${path}`, fields, 'admin', extra)

const NO_CATEGORY = { status: 200, reason: '카테고리가 없는 글은 #null 대신 - 로 표시' }
const SHOWS_NOTICE = { status: 200, reason: '작업 결과를 화면에 알린다' }
const IMAGE_ID = '11111111-1111-4111-8111-111111111111'
const TOOL = { slug: 'new-tool', section: 'tools', label: ' 새 툴 ', href: 'https://new.example.test/a?b=1&c=2', icon: 'box' }

const BLOG = [
    open('/blog/posts', { intended: NO_CATEGORY }),
    open('/blog/posts?q=%EA%B3%B5%EC%A7%80&notice=y&size=5'),
    open('/blog/posts?categoryId=1&tagId=1&hidden=n'),
    open('/blog/posts?status=draft', { intended: NO_CATEGORY }),
    ...['scheduled', 'published', 'hidden', 'revising'].map((status) => open(`/blog/posts?status=${status}`)),
    open('/blog/posts?status=nothing', { intended: NO_CATEGORY }),
    submit('/blog/posts/1/hide', { returnTo: '/admin/blog/posts?page=1&size=20' }),
    submit('/blog/posts/1/hide'),
    submit('/blog/posts/1/notice'),
    submit('/blog/posts/1/comments'),
    submit('/blog/posts/2/publish'),
    submit('/blog/posts/2/publish'),
    submit('/blog/posts/4/publish'),
    submit('/blog/posts/6/publish', { returnTo: '/admin/blog/posts' }),
    submit('/blog/posts/999/publish'),
    submit('/blog/posts/7/delete'),
    submit('/blog/posts/999/delete'),
    open('/blog/posts?flash=ok', { intended: NO_CATEGORY }),
    open('/blog/comments'),
    open('/blog/comments?q=%EA%B8%80&postId=1&userId=compare-user-normal&hidden=n'),
    submit('/blog/comments/2/hide', { returnTo: '/admin/blog/comments?page=1' }),
    submit('/blog/comments/1/delete'),
    submit('/blog/comments/999/delete'),
    open('/blog/categories'),
    submit('/blog/categories', { name: ' 새 카테고리 ' }),
    submit('/blog/categories', { name: '  ' }),
    submit('/blog/categories/3/hide'),
    open('/blog/tags'),
    submit('/blog/tags', { tag: ' 새 태그 ' }),
    submit('/blog/tags', { tag: '' }),
    submit('/blog/tags/4/delete'),
    submit('/blog/tags/1/delete'),
    open('/blog/images'),
    open('/blog/images?q=blog'),
    submit(`/blog/images/${IMAGE_ID}/delete`, { returnTo: '/admin/blog/images?page=1&size=20' }),
    submit('/blog/images/nothing/delete'),
]
const TOOLS = [
    open('/blog/tools'),
    submit('/blog/tools', TOOL),
    submit('/blog/tools', { ...TOOL, slug: 'Not A Slug' }),
    submit('/blog/tools', { ...TOOL, slug: 'mail-tool', href: 'mailto:me@example.test' }),
    submit('/blog/tools', { ...TOOL, slug: 'mail-about', section: 'about', href: 'mailto:me@example.test' }),
    submit('/blog/tools', { ...TOOL, slug: 'other-section', section: 'other' }),
    submit('/blog/tools', { ...TOOL, slug: 'other-icon', icon: 'nothing' }),
    open('/blog/tools/1/edit'),
    open('/blog/tools/1/edit?flash=err&code=conflict'),
    open('/blog/tools/999/edit'),
    submit('/blog/tools/1/update', { ...TOOL, slug: 'tools-mail', label: '고친 이름' }),
    submit('/blog/tools/1/update', { ...TOOL, slug: 'tools-box' }),
    submit('/blog/tools/1/update', { ...TOOL, label: ' ' }),
    submit('/blog/tools/999/update', { ...TOOL, slug: 'gone' }),
    submit('/blog/tools/1/up'),
    submit('/blog/tools/2/up'),
    submit('/blog/tools/2/down'),
    submit('/blog/tools/999/down'),
    submit('/blog/tools/3/hide'),
    submit('/blog/tools/4/delete'),
    submit('/blog/tools/999/delete'),
    submit('/blog/tools', TOOL),
    open('/blog/tools?flash=ok'),
]
const MESSAGES = [
    open('/messages'),
    open('/messages?includeDeleted=y'),
    open('/messages?q=%EB%A9%94%EC%8B%9C%EC%A7%80&userId=compare-user-admin&size=5'),
    open('/messages/compare-message-1'),
    open('/messages/compare-message-2'),
    open('/messages/compare-message-3'),
    open('/messages/nothing'),
    submit('/messages/compare-message-1/delete', { returnTo: '/admin/messages?page=1&size=30' }),
    submit('/messages/compare-message-1/restore'),
    submit('/messages/nothing/delete'),
    open('/messages/follows'),
    open('/messages/follows?size=5&page=2'),
]
const WEATHER = [
    open('/weather/keys'),
    open('/weather/keys?q=%EA%B1%B0%EC%8B%A4'),
    submit('/weather/keys/3/revoke'),
    submit('/weather/keys/999/revoke'),
    open('/weather/logs?to=2030-01-01'),
    open('/weather/logs?endpoint=current&status=200&userId=compare-user-admin&from=2026-01-01&to=2026-01-05'),
    open('/weather/cache'),
    submit('/weather/cache/11/12/drop'),
    open('/weather/cache?flash=ok', { intended: SHOWS_NOTICE }),
]

export const adminContentSuite: CompareSuite = {
    name: 'admin-content',
    mongo: {},
    cases: [...BLOG, ...TOOLS, ...MESSAGES, ...WEATHER],
}
