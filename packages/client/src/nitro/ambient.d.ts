// The NitroUI modules the auto-start code imports; the app being bundled provides them.

declare module "nitro-networking" {
  export const WebSocket: new (url: string) => object
}

declare module "nitro-ui-dev" {
  export const DevBundles: { getServerURL(): string }
}

declare module "virtual:mb-devtools/config" {
  const config: {
    app: string
    platform: "ios" | "android"
    hubUrl: string | null
    hubPort: number
  }
  export default config
}
