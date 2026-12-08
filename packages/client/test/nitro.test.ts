import { afterEach, describe, expect, test } from "bun:test"
import { join } from "node:path"

import { hubUrlFor } from "../src/nitro/hub-url"
import devtoolsPlugin, { type BundlerPluginContext, type DevtoolsPlugin } from "../src/nitro/plugin"

const NITRO_DIR = join(import.meta.dir, "../src/nitro")
const dev: BundlerPluginContext = { root: "/repo/apps/mobile-nitro", platform: "android", mode: "development" }

const devPlugin = (): DevtoolsPlugin => {
  const plugin = devtoolsPlugin(dev)
  if (!plugin) throw new Error("expected a plugin in development")
  return plugin
}

const transform = (plugin: DevtoolsPlugin, code: string, id: string, isEntry: boolean) =>
  plugin.transform.call({ getModuleInfo: () => ({ isEntry }) }, code, id)

describe("hubUrlFor", () => {
  test.each([
    ["http://192.168.1.23:8091", "ws://192.168.1.23:8099/ingest"],
    ["http://localhost:8091/", "ws://localhost:8099/ingest"],
    ["http://[::1]:8091/bundle?x=1", "ws://[::1]:8099/ingest"],
    ["https://mac.local", "ws://mac.local:8099/ingest"],
  ])("%s", (devServer, hub) => expect(hubUrlFor(devServer, 8099)).toBe(hub))

  test("no host", () => {
    expect(hubUrlFor("", 8099)).toBeUndefined()
    expect(hubUrlFor("not a url", 8099)).toBeUndefined()
  })
})

describe("NitroUI bundler plugin", () => {
  afterEach(() => {
    delete process.env.MB_DEVTOOLS_HUB_URL
  })

  test("adds nothing to production builds", () => {
    expect(devtoolsPlugin({ ...dev, mode: "production" })).toBeNull()
  })

  test("routes the app's nitro-networking imports through the reporting shim", () => {
    const plugin = devPlugin()
    expect(plugin.resolveId("nitro-networking", "/repo/apps/mobile-nitro/src/socket.ts")).toBe(
      join(NITRO_DIR, "networking.ts")
    )
    expect(plugin.resolveId("nitro-networking", join(NITRO_DIR, "networking.ts"))).toBeNull()
    expect(plugin.resolveId("nitro-networking", join(NITRO_DIR, "auto.ts"))).toBeNull()
    expect(plugin.resolveId("react", "/repo/apps/mobile-nitro/src/socket.ts")).toBeNull()
  })

  test("serves the config, with the app folder name and the hub override", () => {
    process.env.MB_DEVTOOLS_HUB_URL = "ws://10.0.2.2:8099/ingest"
    const plugin = devPlugin()
    const id = plugin.resolveId("virtual:mb-devtools/config", undefined)
    expect(id).toBe("\0virtual:mb-devtools/config")
    expect(plugin.load(id ?? "")).toBe(
      'export default {"app":"mobile-nitro","platform":"android","hubUrl":"ws://10.0.2.2:8099/ingest","hubPort":8099}'
    )
    expect(plugin.load("/repo/apps/mobile-nitro/src/index.tsx")).toBeNull()
  })

  test("app name and port from app.json options", () => {
    const plugin = devtoolsPlugin(dev, { app: "moonbase", hubPort: 9000 })
    expect(plugin?.load("\0virtual:mb-devtools/config")).toBe(
      'export default {"app":"moonbase","platform":"android","hubUrl":null,"hubPort":9000}'
    )
  })

  test("starts the SDK first in each entry, keeping the entry's line numbers", () => {
    const plugin = devPlugin()
    const code = 'import "./migration"\nregisterApp(App)\n'
    const result = transform(plugin, code, "/repo/apps/mobile-nitro/src/index.tsx", true)
    expect(result?.code).toBe(`import ${JSON.stringify(join(NITRO_DIR, "auto.ts"))};${code}`)
    expect(result?.code.split("\n")).toHaveLength(code.split("\n").length)
    expect(transform(plugin, code, "/repo/apps/mobile-nitro/src/App.tsx", false)).toBeNull()
  })
})
