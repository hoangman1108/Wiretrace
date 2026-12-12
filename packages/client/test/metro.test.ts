import { afterEach, beforeEach, describe, expect, test } from "bun:test"
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

import { withWiretrace } from "../src/metro/index.cjs"

type Resolution = { type: string; filePath?: string }
type Context = { originModulePath: string; dev: boolean; resolveRequest: Resolve }
type Resolve = (context: Context, moduleName: string, platform: string | null) => Resolution
type Config = {
  projectRoot: string
  watchFolders?: readonly string[]
  resolver?: { resolveRequest?: Resolve }
}

const SDK_SRC = join(import.meta.dir, "../src")
const ENTRY = join(SDK_SRC, "react-native/entry.ts")
const AUTO = join(SDK_SRC, "react-native/auto.ts")

let root = ""
const appFile = (name: string) => join(root, name)

/** Metro's own resolver, reduced to mapping a module name to a file in the project. */
const metroResolve: Resolve = (_context, moduleName) => ({ type: "sourceFile", filePath: appFile(moduleName) })

const context = (originModulePath: string, dev = true): Context => ({
  originModulePath,
  dev,
  resolveRequest: metroResolve,
})

const resolverOf = (config: Config): Resolve => {
  const resolve = config.resolver?.resolveRequest
  if (!resolve) throw new Error("expected a resolveRequest")
  return resolve
}

const resolve = (config: Config, from: string, moduleName: string, platform: string | null = "ios", dev = true) =>
  resolverOf(config)(context(from, dev), moduleName, platform)

const wiretrace = (options?: { app?: string; hubPort?: number }): Config =>
  withWiretrace({ projectRoot: root }, options)

describe("withWiretrace", () => {
  beforeEach(() => {
    root = mkdtempSync(join(tmpdir(), "wiretrace-metro-"))
  })

  afterEach(() => {
    rmSync(root, { recursive: true, force: true })
    delete process.env.WIRETRACE_HUB_URL
  })

  test("puts the SDK entry in front of the app's entry and resolves the app entry behind it", () => {
    const config = wiretrace()
    expect(resolve(config, `${root}/.`, "./index")).toEqual({ type: "sourceFile", filePath: ENTRY })
    expect(resolve(config, ENTRY, "wiretrace:app-entry")).toEqual({ type: "sourceFile", filePath: appFile("./index") })
  })

  test("keeps the app entry of each platform apart", () => {
    const config = wiretrace()
    resolve(config, `${root}/.`, "./index", "ios")
    resolve(config, `${root}/.`, "./.expo/.virtual-metro-entry", "android")
    expect(resolve(config, ENTRY, "wiretrace:app-entry", "ios").filePath).toBe(appFile("./index"))
    expect(resolve(config, ENTRY, "wiretrace:app-entry", "android").filePath).toBe(
      appFile("./.expo/.virtual-metro-entry")
    )
  })

  test("knows the main entry by the names Expo, the React Native CLI and package.json give it", () => {
    writeFileSync(join(root, "package.json"), JSON.stringify({ main: "expo-router/entry.js" }))
    const config = wiretrace()
    const names = [
      "./index.js",
      "./.expo/.virtual-metro-entry",
      "./node_modules/expo-router/entry",
      "./node_modules/.bun/expo-router@58.0.29+c1129bcd/node_modules/expo-router/entry",
    ]
    for (const name of names) {
      expect(resolve(config, `${root}/.`, name).filePath).toBe(ENTRY)
    }
  })

  test("leaves lazy bundles alone, such as Expo Router's async routes", () => {
    const config = wiretrace()
    expect(resolve(config, `${root}/.`, "./src/app/(tabs)/index").filePath).toBe(appFile("./src/app/(tabs)/index"))
  })

  test("leaves production, web and non-entry resolutions alone", () => {
    const config = wiretrace()
    expect(resolve(config, `${root}/.`, "./index", "ios", false).filePath).toBe(appFile("./index"))
    expect(resolve(config, `${root}/.`, "./index", "web").filePath).toBe(appFile("./index"))
    for (const runtimeModule of ["metro:runtime/polyfills/require", "expo/internal/async-require-module"]) {
      expect(resolve(config, `${root}/.`, runtimeModule).filePath).toBe(appFile(runtimeModule))
    }
    expect(resolve(config, appFile("App.tsx"), "./screen").filePath).toBe(appFile("./screen"))
  })

  test("fails clearly when the app entry is asked for before Metro resolved it", () => {
    expect(() => resolve(wiretrace(), ENTRY, "wiretrace:app-entry")).toThrow(
      "wiretrace: no app entry resolved yet for platform ios"
    )
  })

  test("runs the app's own resolver for everything it does not handle", () => {
    const seen: string[] = []
    const config = withWiretrace({
      projectRoot: root,
      resolver: {
        resolveRequest: (ctx: Context, moduleName: string, platform: string | null) => {
          seen.push(moduleName)
          return ctx.resolveRequest(ctx, `${moduleName}.custom`, platform)
        },
      },
    })
    expect(resolve(config, `${root}/.`, "./index")).toEqual({ type: "sourceFile", filePath: ENTRY })
    expect(resolve(config, ENTRY, "wiretrace:app-entry").filePath).toBe(appFile("./index.custom"))
    expect(resolve(config, appFile("App.tsx"), "./screen").filePath).toBe(appFile("./screen.custom"))
    expect(seen).toEqual(["./index", "./screen"])
  })

  test("writes the device's start options, with the folder name and the hub override", () => {
    process.env.WIRETRACE_HUB_URL = "ws://10.0.2.2:8099/ingest"
    const config = wiretrace()
    const file = resolve(config, AUTO, "wiretrace:config").filePath
    expect(file).toBe(join(root, "node_modules/.cache/wiretrace/config.js"))
    const app = root.split("/").at(-1)
    expect(readFileSync(file ?? "", "utf8")).toBe(
      `export default {"app":"${app}","hubUrl":"ws://10.0.2.2:8099/ingest","hubPort":8099}\n`
    )
  })

  test("app name and port from options", () => {
    wiretrace({ app: "my-app", hubPort: 9000 })
    expect(readFileSync(join(root, "node_modules/.cache/wiretrace/config.js"), "utf8")).toBe(
      'export default {"app":"my-app","hubUrl":null,"hubPort":9000}\n'
    )
  })

  test("resolves the SDK's react-native from the app, wherever the SDK lives", () => {
    const origins: string[] = []
    const config = withWiretrace({
      projectRoot: root,
      resolver: {
        resolveRequest: (ctx: Context, moduleName: string, platform: string | null) => {
          origins.push(ctx.originModulePath)
          return ctx.resolveRequest(ctx, moduleName, platform)
        },
      },
    })
    resolve(config, AUTO, "react-native")
    resolve(config, appFile("App.tsx"), "react-native")
    resolve(config, AUTO, "../index")
    expect(origins).toEqual([join(root, "package.json"), appFile("App.tsx"), AUTO])
  })

  test("watches the SDK only when Metro does not already", () => {
    expect(wiretrace().watchFolders).toEqual([SDK_SRC])
    expect(withWiretrace({ projectRoot: root, watchFolders: ["/elsewhere"] }).watchFolders).toEqual([
      "/elsewhere",
      SDK_SRC,
    ])
    const repo = join(import.meta.dir, "../../..")
    expect(withWiretrace({ projectRoot: repo }).watchFolders).toBeUndefined()
    expect(withWiretrace({ projectRoot: root, watchFolders: [repo] }).watchFolders).toEqual([repo])
  })
})
