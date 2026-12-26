import { describe, expect, test } from 'bun:test'
import { findUndescribed, listGoldenFiles } from './files'
import { GOLDEN_FUNCTIONS } from './index'

describe('골든 파일의 정의', () => {
    test('저장된 파일은 모두 다시 만들 수 있다', () => {
        const files = listGoldenFiles()
        expect(files).toContain('shared/json-text')
        expect(findUndescribed(files, GOLDEN_FUNCTIONS)).toEqual([])
    })

    test('정의가 없는 파일을 찾는다', () => {
        const files = ['rbms/known', 'rbms/unknown', 'trip/known', 'trip/unused-uploads']
        expect(findUndescribed(files, { rbms: [{ name: 'known' }] })).toEqual(['rbms/unknown', 'trip/known'])
    })
})
