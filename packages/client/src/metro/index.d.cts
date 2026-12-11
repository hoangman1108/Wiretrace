export interface WiretraceMetroOptions {
  /** App name shown in the hub. Defaults to the project folder's name. */
  app?: string
  /** Hub port on the dev server's host (default 8099). */
  hubPort?: number
}

/**
 * Adds Wiretrace to a Metro config. In development bundles for iOS and Android, the SDK starts
 * before the app's entry runs. Production and web bundles are left as they are. When the SDK sits
 * outside the project, its folder is added to `watchFolders`.
 */
export declare function withWiretrace<T extends object>(
  config: T,
  options?: WiretraceMetroOptions
): T & { watchFolders?: readonly string[] }
