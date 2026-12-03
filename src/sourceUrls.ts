export function terrainBaseUrl(address: string) {
  const url = new URL(address)
  url.pathname = url.pathname.replace(/\/layer\.json$/i, '/')
  if (!url.pathname.endsWith('/')) url.pathname += '/'
  url.hash = ''
  return url
}

export function resolveModelAsset(path: string, base: string) {
  if (/^(blob:|data:)/i.test(path)) return path
  const resource = new URL(path, base)
  if (!resource.href.startsWith(base)) throw new Error('模型引用的资源需要位于模型目录内。')
  return resource.href
}

