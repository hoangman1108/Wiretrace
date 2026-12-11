import { WebSocket } from "nitro-networking"
import { DevBundles } from "nitro-ui-dev"
import config from "virtual:wiretrace/config"

import { hubUrlFor } from "../hub-url"
import { type Wiretrace, startWiretrace } from "../index"

// The hub runs on the Mac that serves the dev bundle, so reuse the host the app already found.
const hubUrl = config.hubUrl ?? hubUrlFor(DevBundles.getServerURL(), config.hubPort)

/** Started by the wiretrace bundler plugin before any app code runs. */
export const wiretrace: Wiretrace | undefined = hubUrl
  ? startWiretrace({ hubUrl, app: config.app, platform: config.platform, WebSocket })
  : undefined
