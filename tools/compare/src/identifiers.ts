import type { TableRows } from './diff'

const UNKNOWN_LABEL = '<새 id>'

const findIdentifiers = (texts: string[], pattern: RegExp) => new Set(texts.flatMap((text) => text.match(pattern) ?? []))

/** Identifiers that both sides have. */
export const findSharedIdentifiers = (origin: string[], rust: string[], pattern: RegExp) => {
    const known = findIdentifiers(rust, pattern)
    return new Set([...findIdentifiers(origin, pattern)].filter((identifier) => known.has(identifier)))
}

/**
 * Replaces the identifiers that a server makes up with numbers in the order in which they appear.
 * Two servers that do the same get the same numbers, and one that mixes up two identifiers gets others.
 * Identifiers of the sample data stay as they are, since both sides know them.
 */
export const createIdentifierLabels = (pattern: RegExp, shared: ReadonlySet<string>) => {
    const known = new Set(shared)
    const labels = new Map<string, string>()

    /** Keeps identifiers that both sides were sent, since these are not made up. */
    const keep = (identifiers: Iterable<string>) => {
        for (const identifier of identifiers) if (!labels.has(identifier)) known.add(identifier)
    }

    const label = (identifier: string) => {
        if (known.has(identifier)) return identifier
        const existing = labels.get(identifier)
        if (existing) return existing
        const next = `<id ${labels.size + 1}>`
        labels.set(identifier, next)
        return next
    }

    const labelText = (text: string) => text.replace(pattern, label)
    /** Shows what is known about a text without giving a number to anything new. */
    const describe = (text: string) =>
        text.replace(pattern, (identifier) => (known.has(identifier) ? identifier : (labels.get(identifier) ?? UNKNOWN_LABEL)))

    /**
     * Databases return rows in an order that depends on the identifiers. So the rows that can be told apart without them come first.
     * A number that was given there may then tell others apart. Rows that stay alike get their numbers in the order of the database.
     */
    const labelRows = (tables: TableRows): TableRows => {
        const labelled = new Map([...tables.keys()].map((table) => [table, [] as string[]]))
        const labelPending = (pending: { table: string; row: string }[]) => {
            if (pending.length === 0) return
            const described = pending
                .map((entry) => ({ ...entry, key: `${entry.table} ${describe(entry.row)}` }))
                .toSorted((left, right) => (left.key < right.key ? -1 : Number(left.key > right.key)))
            const isUnique = (index: number) =>
                described[index]?.key !== described[index - 1]?.key && described[index]?.key !== described[index + 1]?.key
            const unique = described.filter((_, index) => isUnique(index))
            const chosen = new Set(unique.length > 0 ? unique : described.slice(0, 1))
            for (const { table, row } of chosen) labelled.get(table)?.push(labelText(row))
            labelPending(described.filter((entry) => !chosen.has(entry)))
        }
        labelPending([...tables].flatMap(([table, rows]) => rows.map((row) => ({ table, row }))))
        return labelled
    }

    return { keep, labelText, labelRows }
}

export type IdentifierLabels = ReturnType<typeof createIdentifierLabels>
