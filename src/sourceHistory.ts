export type SourceKind = 'xyz' | 'mvt' | '3dtiles' | 'geotiff' | 'wms' | 'terrain' | 'vector' | 'model' | 'osgb'

export type RecentSource = {
  address: string
  fileTemplate: string
  sourceLayer: string
  sourceCrs: '' | 'EPSG:4326' | 'EPSG:3857'
  useLastBandAsAlpha: boolean
}

const storageKey = 'gis-preview.recent-sources.v1'
const historyLimit = 20
type History = Record<string, RecentSource[]>

function isRecentSource(value: unknown): value is RecentSource {
  if (!value || typeof value !== 'object') return false
  const entry = value as Record<string, unknown>
  return typeof entry.address === 'string' && entry.address.trim() !== ''
    && typeof entry.fileTemplate === 'string' && typeof entry.sourceLayer === 'string'
    && ['', 'EPSG:4326', 'EPSG:3857'].includes(String(entry.sourceCrs))
    && typeof entry.useLastBandAsAlpha === 'boolean'
}

export function readHistory(): History {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(storageKey) ?? '{}')
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {}
    const history: History = {}
    for (const [key, entries] of Object.entries(parsed)) {
      if (/^(xyz|mvt|3dtiles|geotiff|wms|terrain|vector|model|osgb):(local|url)$/.test(key) && Array.isArray(entries)) {
        history[key] = entries.filter(isRecentSource).slice(0, historyLimit)
      }
    }
    return history
  } catch {
    return {}
  }
}

export function writeHistory(history: History): boolean {
  try {
    localStorage.setItem(storageKey, JSON.stringify(history))
    return true
  } catch {
    return false
  }
}

export function rememberSource(history: History, key: string, entry: RecentSource): History {
  const previous = history[key] ?? []
  return {
    ...history,
    [key]: [entry, ...previous.filter(item => item.address !== entry.address)].slice(0, historyLimit),
  }
}

export function historyLabel(entry: RecentSource, isLocal: boolean) {
  if (isLocal) return entry.address
  try {
    const url = new URL(entry.address)
    return url.origin + url.pathname.replace(/%7B/gi, '{').replace(/%7D/gi, '}') + (url.search ? '?…' : '')
  } catch {
    return '服务地址'
  }
}

