// @ts-check
// Plain CommonJS: Metro loads its config with Node, which does not strip types under node_modules.
const { mkdirSync, readFileSync, writeFileSync } = require("node:fs")
const { basename, isAbsolute, join, relative } = require("node:path")

const SDK_SRC = join(__dirname, "..")
const ENTRY = join(SDK_SRC, "react-native", "entry.ts")
const APP_ENTRY = "wiretrace:app-entry"
const CONFIG = "wiretrace:config"
const NATIVE_PLATFORMS = new Set(["ios", "android"])

/**
 * @typedef {{ type: string, filePath?: string }} Resolution
 * @typedef {{ originModulePath: string, dev: boolean, resolveRequest: ResolveRequest }} ResolutionContext
 * @typedef {(context: ResolutionContext, moduleName: string, platform: string | null) => Resolution} ResolveRequest
 * @typedef {{
 *   projectRoot?: string,
 *   watchFolders?: readonly string[],
 *   resolver?: { resolveRequest?: ResolveRequest | null },
 * }} MetroConfig
 * @typedef {{ app?: string, hubPort?: number }} WiretraceMetroOptions
 */

/**
 * Metro resolves a bundle's entry from `<root>/.` and names it after the URL path, which always
 * starts with `./`. Metro's own module system and async-require module are resolved from there
 * too, but under bare names such as `metro:runtime/polyfills/require`.
 * @param {ResolutionContext} context
 * @param {string} moduleName
 * @param {string | null} platform
 */
const isBundleEntry = (context, moduleName, platform) =>
  context.dev &&
  platform !== null &&
  NATIVE_PLATFORMS.has(platform) &&
  context.originModulePath.endsWith("/.") &&
  moduleName.startsWith("./")

/**
 * @param {string} path
 * @param {string} dir
 */
const isInside = (path, dir) => {
  const rel = relative(dir, path)
  return rel === "" || (!rel.startsWith("..") && !isAbsolute(rel))
}

/**
 * Writes the start options the device reads as `wiretrace:config` and returns the file's path.
 * The file sits under the project's node_modules so Metro already watches it and git ignores it.
 * @param {string} projectRoot
 * @param {{ app: string, hubUrl: string | null, hubPort: number }} config
 */
const writeConfig = (projectRoot, config) => {
  const dir = join(projectRoot, "node_modules", ".cache", "wiretrace")
  const file = join(dir, "config.js")
  const code = `export default ${JSON.stringify(config)}\n`
  let current = ""
  try {
    current = readFileSync(file, "utf8")
  } catch {
    // No config yet: written below.
  }
  if (current !== code) {
    mkdirSync(dir, { recursive: true })
    writeFileSync(file, code)
  }
  return file
}

/**
 * Adds Wiretrace to a Metro config. In development bundles for iOS and Android, the SDK starts
 * before the app's entry runs and reports `fetch`, `WebSocket`, `console` and errors. Production
 * bundles and web bundles are left as they are: the SDK is not in them.
 *
 * `WIRETRACE_HUB_URL` overrides the hub address the device would otherwise derive from the
 * dev server's host.
 *
 * @template {MetroConfig} T
 * @param {T} config
 * @param {WiretraceMetroOptions} [options]
 * @returns {T}
 */
const withWiretrace = (config, options = {}) => {
  const projectRoot = config.projectRoot ?? process.cwd()
  const configFile = writeConfig(projectRoot, {
    app: options.app ?? basename(projectRoot),
    hubUrl: process.env.WIRETRACE_HUB_URL ?? null,
    hubPort: options.hubPort ?? 8099,
  })
  const upstream = config.resolver?.resolveRequest ?? undefined
  /** The app's own entry per platform, which `wiretrace:app-entry` stands for. */
  const appEntries = new Map()

  /** @type {ResolveRequest} */
  const resolveRequest = (context, moduleName, platform) => {
    if (moduleName === CONFIG) return { type: "sourceFile", filePath: configFile }
    if (moduleName === APP_ENTRY) {
      const appEntry = appEntries.get(platform)
      if (!appEntry) throw new Error(`wiretrace: no app entry resolved yet for platform ${platform}`)
      return appEntry
    }
    // The SDK may sit outside the app, in a Wiretrace checkout: its `react-native` is the app's.
    const from =
      moduleName === "react-native" && isInside(context.originModulePath, SDK_SRC)
        ? { ...context, originModulePath: join(projectRoot, "package.json") }
        : context
    const resolution = (upstream ?? context.resolveRequest)(from, moduleName, platform)
    if (resolution.type !== "sourceFile" || !isBundleEntry(context, moduleName, platform)) return resolution
    appEntries.set(platform, resolution)
    return { type: "sourceFile", filePath: ENTRY }
  }

  // Metro only serves files under its watch folders, which a checkout outside the app is not.
  const watchFolders = config.watchFolders ?? []
  const watched = [projectRoot, ...watchFolders].some((folder) => isInside(SDK_SRC, folder))

  return {
    ...config,
    ...(watched ? {} : { watchFolders: [...watchFolders, SDK_SRC] }),
    resolver: { ...config.resolver, resolveRequest },
  }
}

module.exports = { withWiretrace }
