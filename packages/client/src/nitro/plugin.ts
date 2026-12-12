import { basename, join } from "node:path"

/** What NitroUI passes to a plugin listed in app.json's `bundler.plugins`. */
export interface BundlerPluginContext {
  root: string
  platform: "ios" | "android" | undefined
  mode: "development" | "production"
}

/** The second element of `["@wiretrace/client/nitro-plugin", { ... }]` in app.json. */
export interface DevtoolsPluginOptions {
  /** App name shown in the hub. Defaults to the app folder's name. */
  app?: string
  /** Hub port on the dev server's host (default 8099). */
  hubPort?: number
}

/** The part of Rolldown's plugin context that `resolveId` uses. */
export interface ResolveContext {
  resolve(source: string, importer: string, options: { skipSelf: boolean }): Promise<unknown>
}

/** The Rolldown hooks this plugin uses. */
export interface DevtoolsPlugin {
  name: string
  resolveId(this: ResolveContext, source: string, importer: string | undefined): string | null | Promise<unknown>
  load(id: string): string | null
  transform(
    this: { getModuleInfo(id: string): { isEntry: boolean } | null },
    code: string,
    id: string
  ): { code: string; map: null } | null
}

const CONFIG_ID = "virtual:wiretrace/config"
const RESOLVED_CONFIG_ID = `\0${CONFIG_ID}`
const NITRO_DIR = import.meta.dir
const SDK_DIR = join(NITRO_DIR, "..")
const AUTO_START = join(NITRO_DIR, "auto.ts")
const NETWORKING_SHIM = join(NITRO_DIR, "networking.ts")
/** Packages the SDK imports from the app. */
const APP_PACKAGES = new Set(["nitro-networking", "nitro-ui-dev"])

/**
 * NitroUI bundler plugin. In development builds it starts the SDK before the app's entry runs and
 * routes the app's `nitro-networking` imports through a reporting WebSocket. Production builds
 * get nothing: the SDK is not bundled at all. `WIRETRACE_HUB_URL` overrides the hub address.
 */
const wiretracePlugin = (context: BundlerPluginContext, options?: DevtoolsPluginOptions): DevtoolsPlugin | null => {
  if (context.mode !== "development") return null
  const config = {
    app: options?.app ?? basename(context.root),
    platform: context.platform ?? "ios",
    hubUrl: process.env.WIRETRACE_HUB_URL ?? null,
    hubPort: options?.hubPort ?? 8099,
  }
  const appImporter = join(context.root, "package.json")
  return {
    name: "wiretrace",
    resolveId(source, importer) {
      if (source === CONFIG_ID) return RESOLVED_CONFIG_ID
      if (!APP_PACKAGES.has(source)) return null
      const fromSdk = importer?.startsWith(SDK_DIR) ?? false
      if (!fromSdk) return source === "nitro-networking" ? NETWORKING_SHIM : null
      // The SDK may sit outside the app, in a Wiretrace checkout: these packages are the app's.
      return this.resolve(source, appImporter, { skipSelf: true })
    },
    load(id) {
      return id === RESOLVED_CONFIG_ID ? `export default ${JSON.stringify(config)}` : null
    },
    transform(code, id) {
      if (!this.getModuleInfo(id)?.isEntry || id.startsWith(SDK_DIR)) return null
      // Same line as the entry's first line, so its line numbers stay as they are.
      return { code: `import ${JSON.stringify(AUTO_START)};${code}`, map: null }
    },
  }
}

export default wiretracePlugin
