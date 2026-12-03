export const basemaps = {
  streets: {
    label: 'OpenStreetMap 街道',
    url: 'https://tile.openstreetmap.org/{z}/{x}/{y}.png',
    maxZoom: 19,
    attribution: '<a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noopener noreferrer">© OpenStreetMap contributors</a>',
  },
  topo: {
    label: 'NASA ASTER 地形晕渲',
    url: 'https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/ASTER_GDEM_Color_Shaded_Relief/default/GoogleMapsCompatible_Level12/{z}/{y}/{x}.jpg',
    maxZoom: 12,
    attribution: '<a href="https://www.earthdata.nasa.gov/data/tools/gibs" target="_blank" rel="noopener noreferrer">NASA / METI ASTER GDEM · GIBS</a>',
  },
  satellite: {
    label: 'NASA Blue Marble 卫星影像',
    url: 'https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/BlueMarble_ShadedRelief_Bathymetry/default/GoogleMapsCompatible_Level8/{z}/{y}/{x}.jpg',
    maxZoom: 8,
    attribution: '<a href="https://www.earthdata.nasa.gov/data/tools/gibs" target="_blank" rel="noopener noreferrer">NASA Earth Observatory / GIBS</a>',
  },
} as const

export type BasemapId = 'none' | keyof typeof basemaps
export const defaultBasemap: BasemapId = 'none'
export const basemapLayerId = 'builtin-basemap'
export function getBasemap(id: BasemapId) {
  return id === 'none' ? undefined : basemaps[id]
}

export function basemapInsertionPoint(layerIds: string[]) {
  return layerIds.find(id => id !== 'background' && id !== basemapLayerId)
}

