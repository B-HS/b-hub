import { prosemirrorJSONToYDoc, yDocToProsemirrorJSON } from '@tiptap/y-tiptap'
import { Schema, type MarkSpec, type NodeSpec } from 'prosemirror-model'
import * as Y from 'yjs'
import contract from '../../../../contract/memo/schema.json'

type Attributes = { attributes?: string[] }

export const SCHEMA_VERSION = contract.version
const ROOT = contract.root

const createAttributes = (names: string[] = []) => Object.fromEntries(names.map((name) => [name, { default: null }]))

/** The rules of the editor, as far as the contract has them. Everything that only matters on a screen is missing. */
export const createSchema = () => {
    const nodes = Object.entries<NodeSpec & Attributes>(contract.nodes).map(([name, { attributes, ...spec }]) => [
        name,
        { ...spec, attrs: createAttributes(attributes) },
    ])
    const marks = Object.entries<MarkSpec & Attributes>(contract.marks).map(([name, { attributes, ...spec }]) => [
        name,
        { ...spec, attrs: createAttributes(attributes) },
    ])
    return new Schema({ topNode: 'doc', nodes: Object.fromEntries(nodes), marks: Object.fromEntries(marks) })
}

const schema = createSchema()

/** Creates a document from the JSON of the editor, as the editor itself would. */
export const createDocument = (json: unknown) => prosemirrorJSONToYDoc(schema, json, ROOT)

/** Reads a document as the editor does. Throws when the editor would not accept it. */
export const readDocument = (document: Y.Doc) => {
    const json = yDocToProsemirrorJSON(document, ROOT)
    schema.nodeFromJSON(json).check()
    return json
}

export const getBody = (document: Y.Doc) => document.getXmlFragment(ROOT)
export const encode = (update: Uint8Array) => Buffer.from(update).toString('base64')
export const decode = (text: string) => new Uint8Array(Buffer.from(text, 'base64'))
