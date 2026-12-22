import type { CompareSuite } from '../types'
import { adminContentSuite } from './admin-content'
import { adminPagesSuite } from './admin-pages'
import { adminServicesSuite } from './admin-services'
import { aiSuite } from './ai'
import { apiTokenSuite } from './api-tokens'
import { authSuite } from './auth'
import { authAdminSuite } from './auth-admin'
import { blogPostsSuite } from './blog-posts'
import { blogSiteSuite } from './blog-site'
import { blogTaxonomySuite } from './blog-taxonomy'
import { calendarSuite } from './calendar'
import { driveSuite } from './drive'
import { httpSuite } from './http'
import { imagesSuite } from './images'
import { logsSuite } from './logs'
import { mailSuite } from './mail'
import { manageMailSuite } from './manage-mail'
import { managePagesSuite } from './manage-pages'
import { metricsSuite } from './metrics'
import { pagesSuite } from './pages'
import { resumeSuite } from './resume'
import { spotifySuite } from './spotify'
import { weatherSuite } from './weather'

export const SUITES: CompareSuite[] = [
    httpSuite,
    authSuite,
    authAdminSuite,
    aiSuite,
    apiTokenSuite,
    blogTaxonomySuite,
    blogPostsSuite,
    blogSiteSuite,
    calendarSuite,
    driveSuite,
    imagesSuite,
    logsSuite,
    mailSuite,
    metricsSuite,
    pagesSuite,
    adminPagesSuite,
    adminContentSuite,
    adminServicesSuite,
    managePagesSuite,
    manageMailSuite,
    resumeSuite,
    spotifySuite,
    weatherSuite,
]
