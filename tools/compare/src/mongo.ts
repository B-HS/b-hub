import { MongoClient } from 'mongodb'
import { getMongoUri, type Side } from './config'
import type { MongoSeed } from './types'

const DATABASE = 'metrics'
const COLLECTIONS = ['metrics_logs', 'metrics_devices'] as const

export const createMongoReader = async (side: Side, seed: MongoSeed) => {
    const client = await MongoClient.connect(getMongoUri(side))
    const database = client.db(DATABASE)
    await Promise.all(COLLECTIONS.map(async (name) => database.collection(name).deleteMany({})))
    await Promise.all(
        Object.entries(seed).map(async ([name, documents]) => {
            if (documents.length > 0) await database.collection(name).insertMany(documents.map((document) => ({ ...document })))
        }),
    )

    const readCollections = async () => {
        const entries = await Promise.all(
            COLLECTIONS.map(async (name) => {
                const documents = await database
                    .collection(name)
                    .find({}, { projection: { _id: 0 } })
                    .toArray()
                return [name, documents.map((document) => JSON.stringify(document, Object.keys(flatten(document)).toSorted()))] as const
            }),
        )
        return new Map<string, string[]>(entries)
    }

    return { readCollections, close: async () => client.close() }
}

const flatten = (value: unknown): Record<string, true> => {
    if (Array.isArray(value)) return Object.assign({}, ...value.map(flatten))
    if (typeof value !== 'object' || value === null || value instanceof Date) return {}
    return Object.assign({}, ...Object.entries(value).map(([key, nested]) => ({ [key]: true, ...flatten(nested) })))
}
