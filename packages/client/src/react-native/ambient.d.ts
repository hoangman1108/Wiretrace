// What the React Native start code imports: `react-native` comes from the app being bundled, the
// `wiretrace:` modules from the resolver that `withWiretrace` adds to the app's Metro config.

declare module "react-native" {
  export const Platform: { OS: string }
  export const TurboModuleRegistry: { get<T>(name: string): T | null }
}

declare module "wiretrace:config" {
  const config: {
    app: string
    hubUrl: string | null
    hubPort: number
  }
  export default config
}

declare module "wiretrace:app-entry" {}
