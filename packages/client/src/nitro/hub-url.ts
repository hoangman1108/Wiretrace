/** `ws://<dev server host>:<port>/ingest`, or undefined when the dev server URL has no host. */
export const hubUrlFor = (devServerUrl: string, port: number): string | undefined => {
  const host = /^[a-z][a-z\d+.-]*:\/\/(?:[^@/]*@)?(\[[^\]]+\]|[^:/?#]+)/i.exec(devServerUrl)?.[1]
  return host ? `ws://${host}:${port}/ingest` : undefined
}
