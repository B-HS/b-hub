import type { CompareSuite } from '../types'
import { apiTokenSuite } from './api-tokens'
import { authSuite } from './auth'
import { blogTaxonomySuite } from './blog-taxonomy'
import { httpSuite } from './http'
import { logsSuite } from './logs'
import { metricsSuite } from './metrics'
import { resumeSuite } from './resume'
import { weatherSuite } from './weather'

export const SUITES: CompareSuite[] = [httpSuite, authSuite, apiTokenSuite, blogTaxonomySuite, logsSuite, metricsSuite, resumeSuite, weatherSuite]
