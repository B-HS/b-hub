import { gunzipSync } from 'bun'

type Row = Record<string, unknown>

const COMPRESSED_TABLES = new Set(['rbms_play_trace', 'rbms_chart_pattern'])

/** The same text can be compressed in more than one way, and what reads a row writes its bytes as numbers. */
const readCompressed = ({ data, stored_size: _, ...row }: Row): Row => {
    const bytes = Object.values((data as { data?: number[] }).data ?? (data as Record<string, number>))
    try {
        return { ...row, data: new TextDecoder().decode(gunzipSync(new Uint8Array(bytes))) }
    } catch {
        return { ...row, data: bytes.join(' ') }
    }
}

const ofAccount = ({ user_id, ...row }: Row): Row => ({ ...row, account_id: user_id })

/** Where the traces of runs and the layouts of charts are in the new hub. */
export const RBMS_TRACE_TABLES = {
    play_trace: { convert: (row: Row) => readCompressed(ofAccount(row)) },
    chart_pattern: { convert: ({ uploaded_by, ...row }: Row) => readCompressed({ ...row, uploaded_by_account_id: uploaded_by }) },
    play_share_setting: { convert: ofAccount },
    play_profile: { convert: ofAccount },
    training_chart: { convert: ofAccount },
}

export const readHubTrace = (table: string, row: Row) => (COMPRESSED_TABLES.has(table) ? readCompressed(row) : row)
