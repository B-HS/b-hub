import { simpleParser, type AddressObject } from 'mailparser'

const readAddresses = (addresses: AddressObject | AddressObject[] | undefined) =>
    [addresses ?? []].flat().flatMap(({ value }) => value.map(({ name, address }) => `${name} <${address}>`))

const readList = (value: string | string[] | undefined) => [value ?? []].flat()

export const describeMail = async (source: Uint8Array) => {
    const mail = await simpleParser(Buffer.from(source), { keepCidLinks: true })
    return {
        subject: mail.subject ?? '',
        to: readAddresses(mail.to),
        cc: readAddresses(mail.cc),
        bcc: readAddresses(mail.bcc),
        inReplyTo: mail.inReplyTo ?? '',
        references: readList(mail.references),
        text: (mail.text ?? '').trim(),
        html: (mail.html || '').trim(),
        attachments: mail.attachments
            .map(({ filename, contentType, contentDisposition, cid, related, content }) => ({
                filename,
                contentType,
                contentDisposition,
                cid,
                related,
                hash: Bun.SHA256.hash(content, 'hex'),
            }))
            .toSorted((left, right) => String(left.filename).localeCompare(String(right.filename))),
    }
}
