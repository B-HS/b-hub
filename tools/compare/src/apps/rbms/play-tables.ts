type Row = Record<string, unknown>
type Table = { name?: string; convert?: (row: Row) => Row | null }

/** The original calls an account a user. In the new hub that is somebody else, so the columns have other names there. */
const renaming =
    (names: Readonly<Record<string, string>>) =>
    (row: Row): Row =>
        Object.fromEntries(Object.entries(row).map(([column, value]) => [names[column] ?? column, value]))

const OF_ACCOUNT: Table = { convert: renaming({ user_id: 'account_id' }) }

/** Where the rows about charts, scores and replays are in the new hub. Accounts and sessions have another shape and are compared with their own endpoints. */
export const RBMS_PLAY_TABLES: Record<string, Table | null> = {
    user: null,
    session: null,
    account: null,
    verification: null,
    api_token: OF_ACCOUNT,
    score: OF_ACCOUNT,
    chart_best: OF_ACCOUNT,
    replay: OF_ACCOUNT,
    setting_blob: OF_ACCOUNT,
    submission_audit: OF_ACCOUNT,
    rival: { convert: renaming({ user_id: 'account_id', rival_id: 'rival_account_id' }) },
    chart_blocklist: { convert: renaming({ added_by: 'added_by_account_id' }) },
}
