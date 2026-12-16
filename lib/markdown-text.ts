export const EXCERPT_MAX_LENGTH = 200
export const READING_CHARS_PER_MINUTE = 500

const EXCERPT_ELLIPSIS = '…'
const MIN_READING_MINUTES = 1
const CODE_FENCE_PATTERN = /```[\s\S]*?```/g
const ZERO_WIDTH_PATTERN = /[\u200B\u2060\uFEFF]/g
const DASH_RULE_PATTERN = /^(?=.*-{3})[ \t|:-]+$/gm
const UNDERSCORE_RULE_PATTERN = /^[ \t]*(?:_[ \t]*){3,}$/gm
const URL_PATTERN = /https?:\/\/\S+/g
const IMAGE_PATTERN = /!\[[^\]]*\]\([^)]*\)/g
const LINK_PATTERN = /\[([^\]]*)\]\([^)]*\)/g
const HTML_TAG_PATTERN = /<[^>]+>/g
const BLOCK_MARKER_PATTERN = /^\s{0,3}(?:#{1,6}|>|[-*+]|\d+\.)\s+/gm
const TASK_MARKER_PATTERN = /\[[ xX]\]\s+/g
const INLINE_CODE_PATTERN = /`([^`]*)`/g
const EMPHASIS_PATTERN = /[*~]+/g
const TABLE_PIPE_PATTERN = /\|/g
const WHITESPACE_RUN_PATTERN = /\s+/g
const WHITESPACE_PATTERN = /\s/g

export const stripMarkdown = (markdown: string) =>
    markdown
        .replace(ZERO_WIDTH_PATTERN, '')
        .replace(CODE_FENCE_PATTERN, ' ')
        .replace(DASH_RULE_PATTERN, ' ')
        .replace(UNDERSCORE_RULE_PATTERN, ' ')
        .replace(IMAGE_PATTERN, ' ')
        .replace(LINK_PATTERN, '$1')
        .replace(URL_PATTERN, ' ')
        .replace(HTML_TAG_PATTERN, ' ')
        .replace(BLOCK_MARKER_PATTERN, '')
        .replace(TASK_MARKER_PATTERN, '')
        .replace(INLINE_CODE_PATTERN, '$1')
        .replace(EMPHASIS_PATTERN, '')
        .replace(TABLE_PIPE_PATTERN, ' ')
        .replace(WHITESPACE_RUN_PATTERN, ' ')
        .trim()

export const createExcerpt = (markdown: string) => {
    const plain = stripMarkdown(markdown)
    if (plain.length <= EXCERPT_MAX_LENGTH) return plain

    return `${plain.slice(0, EXCERPT_MAX_LENGTH).trimEnd()}${EXCERPT_ELLIPSIS}`
}

export const countReadingMinutes = (markdown: string) => {
    const characterCount = markdown.replace(CODE_FENCE_PATTERN, '').replace(URL_PATTERN, '').replace(WHITESPACE_PATTERN, '').length

    return Math.max(MIN_READING_MINUTES, Math.ceil(characterCount / READING_CHARS_PER_MINUTE))
}
