import type { CompareSuite } from '../types'
import { blogTaxonomySuite } from './blog-taxonomy'
import { httpSuite } from './http'

export const SUITES: CompareSuite[] = [httpSuite, blogTaxonomySuite]
