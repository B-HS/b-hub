import type { CompareSuite } from '../types'
import { apiTokenSuite } from './api-tokens'
import { blogTaxonomySuite } from './blog-taxonomy'
import { httpSuite } from './http'
import { logsSuite } from './logs'
import { resumeSuite } from './resume'

export const SUITES: CompareSuite[] = [httpSuite, apiTokenSuite, blogTaxonomySuite, logsSuite, resumeSuite]
