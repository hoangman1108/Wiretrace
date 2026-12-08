import { WebSocket } from "nitro-networking"
import { DevBundles } from "nitro-ui-dev"
import config from "virtual:mb-devtools/config"

import { type Devtools, startDevtools } from "../index"
import { hubUrlFor } from "./hub-url"

// The hub runs on the Mac that serves the dev bundle, so reuse the host the app already found.
const hubUrl = config.hubUrl ?? hubUrlFor(DevBundles.getServerURL(), config.hubPort)

/** Started by the mb-devtools bundler plugin before any app code runs. */
export const devtools: Devtools | undefined = hubUrl
  ? startDevtools({ hubUrl, app: config.app, platform: config.platform, WebSocket })
  : undefined
