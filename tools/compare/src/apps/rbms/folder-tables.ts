type Row = Record<string, unknown>

/** The original calls an account a user. In the new hub that is somebody else. */
const convert = ({ user_id, ...row }: Row): Row => ({ ...row, account_id: user_id })

/** Where the folders and the charts that were made for a player are in the new hub. */
export const RBMS_FOLDER_TABLES = {
    user_folder: { convert },
    training_chart: { convert },
}
